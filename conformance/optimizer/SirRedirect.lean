import SirBranchFacts
import SirPasses
import SirSccp

namespace Optimizer.Sir.Execution.Predicate
open SSA Dce Plane Projected

abbrev Env := Nat → Bool → Bool
def Correct {w : Nat → Nat} (t : Env) (s : Frame w) :=
  ∀ r f, t r f → Matches f (s.regs r)
def ScopedEnv (t : Env) (a : SSA.Set) := ∀ r f, t r f → a r

structure Row (w : Nat → Nat) (sign : Nat → Bool) (four : Bool) where
  src : Instruction w
  next : Env → Bool → Bool
  edit : Env → Instruction w
  dst : ∀ t, (info (edit t)).dst = (info src).dst
  uses : ∀ t, required (edit t) ⊆ required src
  same : ∀ t s, Correct t s → execute four sign (edit t) s = execute four sign src s
  predicts : ∀ t s, Correct t s → ∀ d, (info src).dst = some d → ∀ f, next t f →
    Matches f ((execute four sign src s).2.1.regs d)

variable {w : Nat → Nat} {sign : Nat → Bool} {four : Bool}
  {s : Frame w} {k : Terminator} {xs : Code w} {a : SSA.Set} {t : Env}

theorem Matches.resize {m n : Nat} {x : Word m} {f : Bool} (h : Matches f x) (eq : m = n) :
    Matches f (eq ▸ x : Word n) := by subst n; exact h

namespace Row

def advance (row : Row w sign four) (t : Env) : Env := fun r f =>
  t r f || ((info row.src).dst == some r && row.next t f)

theorem step (row : Row w sign four) (scope : Scoped k (row.src :: xs) a)
    (read : (info row.src).readsAll = false)
    (ok : Correct t s) (live : ScopedEnv t a) :
    Correct (row.advance t) (execute four sign row.src s).2.1 ∧
    ScopedEnv (row.advance t) (afterDef a row.src) := by
  simp only [Correct, ScopedEnv, advance, Bool.or_eq_true, Bool.and_eq_true, beq_iff_eq]
  constructor
  · rintro r f (old | ⟨dst, claim⟩)
    · have eq := keeps four sign s row.src read (scope.fresh_head (live _ _ old))
      rw [Subst.value_congr (Matches f) eq]
      exact ok _ _ old
    · exact row.predicts t s ok _ dst f claim
  · rintro r f (old | ⟨dst, _⟩)
    · exact .inl (live _ _ old)
    · exact .inr dst

def dynamic (i : Instruction w) : Row w sign four where
  src := i
  next := fun _ _ => false
  edit := fun _ => i
  dst := fun _ => rfl
  uses := fun _ => List.Subset.refl _
  same := fun _ _ _ => rfl
  predicts := by intros; contradiction

def copies (w : Nat → Nat) (t : Env) (d x : Nat) (f : Bool) :=
  sameWidth (w d) (w x) && t x f

theorem copied (ok : Correct t s) {d x : Nat} {f : Bool} (hit : copies w t d x f)
    (sign : Nat → Bool) :
    Matches f ((execute four sign (.localOp (.ident d x)) s).2.1.regs d) := by
  simp only [copies, same_width, Bool.and_eq_true, beq_iff_eq] at hit
  simp only [execute, Sir.step, write, ↓reduceDIte, cast_same hit.1.symm]
  exact (ok _ _ hit.2).resize hit.1.symm

def identity (d x : Nat) : Row w sign four where
  src := .localOp (.ident d x)
  next := fun t => copies w t d x
  edit := fun _ => .localOp (.ident d x)
  dst := fun _ => rfl
  uses := fun _ => List.Subset.refl _
  same := fun _ _ _ => rfl
  predicts := by
    intro t s ok r dst f hit
    obtain rfl := Option.some.inj dst
    exact copied ok hit sign

#print axioms step
#print axioms copied
#print axioms identity
end Row
end Optimizer.Sir.Execution.Predicate

namespace Optimizer.Sir.Execution.Predicate
open SSA Dce Plane
variable {w : Nat → Nat} {sign : Nat → Bool} {four : Bool}

theorem Matches.select {m n : Nat} {c : Word m} {flag : Bool} (h : Matches flag c) (y z : Word n) :
    mux c y z = if flag then y else z := by
  simp [mux, show c.mask = 0 from h.1, ← h.2]

namespace Row

def muxRow (d c y n : Nat) (hy : w y = w d) (hn : w n = w d) : Row w sign four where
  src := .localOp (.mux d c y n hy hn)
  edit := fun t =>
    if t c true then .localOp (.ident d y)
    else if t c false then .localOp (.ident d n)
    else .localOp (.mux d c y n hy hn)
  next := fun t f =>
    if t c true then copies w t d y f
    else if t c false then copies w t d n f
    else false
  dst := by
    intro t
    split
    · rfl
    · split <;> rfl
  uses := by
    intro t
    split
    · exact (show [y] ⊆ [c,y,n] by simp)
    · split
      · exact (show [n] ⊆ [c,y,n] by simp)
      · exact List.Subset.refl _
  same := by
    intro t s ok
    split
    · rename_i yes
      simp only [execute, Sir.step, (ok _ _ yes).select, ↓reduceIte, cast_same hy]
    · split
      · rename_i no
        simp only [execute, Sir.step, (ok _ _ no).select, Bool.false_eq_true, ↓reduceIte, cast_same hn]
      · rfl
  predicts := by
    intro t s ok r dst f hit
    obtain rfl := Option.some.inj dst
    split at hit
    · rename_i yes
      simp only [execute, Sir.step, write, ↓reduceDIte, (ok _ _ yes).select, ↓reduceIte]
      exact (ok _ _ (Bool.and_eq_true_iff.mp hit).2).resize hy
    · split at hit
      · rename_i no
        simp only [execute, Sir.step, write, ↓reduceDIte, (ok _ _ no).select, Bool.false_eq_true]
        exact (ok _ _ (Bool.and_eq_true_iff.mp hit).2).resize hn
      · contradiction

def basic (sign : Nat → Bool) (four : Bool) : Instruction w → Row w sign four
  | .localOp (.ident d x) => identity d x
  | .localOp (.mux d c y n hy hn) => muxRow d c y n hy hn
  | i => dynamic i

@[simp] theorem basic_src (sign : Nat → Bool) (four : Bool) (i : Instruction w) :
    (basic sign four i).src = i := by
  cases i with
  | localOp op => cases op <;> rfl
  | _ => rfl

#print axioms Matches.select
#print axioms muxRow
#print axioms basic_src
end Row
end Optimizer.Sir.Execution.Predicate

namespace Optimizer.Sir.Execution.Shortcut
open SSA Dce

/-- A static path through private definitions and parameterless blocks. -/
inductive Trail (u : FiniteUnit) : Nat → Nat → Prop where
  | refl (i) : Trail u i i
  | step {i b e j} (found : u.code.blocks i = some b) (empty : b.params = [])
      (privateDefs : Hidden u b) (link : e ∈ successors b.term) (args : e.args = [])
      (tail : Trail u e.target j) : Trail u i j

/-- The concrete execution along the shortcut has no observable steps.
    The choice of intermediate frames can depend on the incoming values. -/
inductive Delay (u : FiniteUnit) (four : Bool) :
    Nat → Frame u.code.width → Nat → Frame u.code.width → Prop where
  | refl (i s) : Delay u four i s i s
  | step {i s e t j v} (run : Took u four i s e t)
      (silent : (body four u.code.signed run.src.instructions s).1 = [])
      (same : FrameLink (visible u) s t)
      (later : Delay u four e.target t j v) : Delay u four i s j v

variable {u : FiniteUnit} {i j pc : Nat} {four : Bool} {s t : Frame u.code.width}
  {b : Block u.code.width}

theorem Trail.target (path : Trail u i j) (hb : u.code.blocks i = some b) :
    ∃ c, u.code.blocks j = some c ∧ c.params = b.params := by
  induction path generalizing b with
  | refl => exact ⟨_, hb, rfl⟩
  | @step i a e j found empty _ link args _ ih =>
    rw [found] at hb; cases hb
    obtain ⟨t, ht, fit⟩ := FiniteUnit.target_block found link
    have hp : t.params = [] := by simpa [args] using fit
    obtain ⟨c, hc, eq⟩ := ih ht
    exact ⟨_, hc, eq.trans (hp.trans empty.symm)⟩

theorem Delay.enter (h : Delay u four i s j t) (inI : Entered u four i s) :
    Entered u four j t := by
  induction h with
  | refl => exact inI
  | step run _ _ _ ih => exact ih (.step inI run)

theorem Delay.link (h : Delay u four i s j t) {v : Frame u.code.width}
    (pre : FrameLink (visible u) s v) : FrameLink (visible u) t v := by
  induction h with
  | refl => exact pre
  | step _ _ mid _ ih =>
    exact ih ⟨mid.world.symm.trans pre.world,
      fun r m => (mid.regs r m).symm.trans (pre.regs r m)⟩

structure Route (u : FiniteUnit) (four : Bool) (pc : Nat) (e : Edge) where
  dest : Nat
  staticPath : Trail u e.target dest
  follows : Valid u → Copies.Explicit u → ∀ s t, Entered u four pc s → Took u four pc s e t →
    ∃ v, Delay u four e.target t dest v

def keep (u : FiniteUnit) (four : Bool) (pc : Nat) (e : Edge) : Route u four pc e :=
  ⟨e.target, .refl _, fun _ _ _ _ _ _ => ⟨_, .refl ..⟩⟩

abbrev Plan (u : FiniteUnit) (four : Bool) :=
  (pc : Nat) → (e : Edge) → Route u four pc e

#print axioms Trail.target
#print axioms Delay.enter
#print axioms Delay.link
#print axioms keep
end Optimizer.Sir.Execution.Shortcut

namespace Optimizer.Sir.Execution.Shortcut
open SSA Dce

variable {u : FiniteUnit} {four : Bool} (p : Plan u four) (pc : Nat)
  {e : Edge} {k : Terminator} {s : Frame u.code.width}

def edge (e : Edge) : Edge := ⟨(p pc e).dest, e.args⟩

def term : Terminator → Terminator
  | .jump x => .jump (edge p pc x)
  | .branch r y n => .branch r (edge p pc y) (edge p pc n)
  | k => k

theorem uses (k : Terminator) : termUses (term p pc k) = termUses k := by
  cases k <;> simp [termUses, term, successors, Projected.controlUses, edge]

theorem targets (m : e ∈ successors (term p pc k)) :
    ∃ f ∈ successors k, ∃ r : Route u four pc f, e = ⟨r.dest, f.args⟩ := by
  cases k with
  | jump f =>
    exact ⟨f, List.mem_cons_self, p pc f, List.mem_singleton.mp m⟩
  | branch x y n =>
    rcases List.mem_cons.mp m with hit | hit
    · exact ⟨y, List.mem_cons_self, p pc y, hit⟩
    · exact ⟨n, List.mem_cons_of_mem _ List.mem_cons_self, p pc n, List.mem_singleton.mp hit⟩
  | switch => exact ⟨e, m, keep .., rfl⟩
  | ret | error => contradiction

theorem chosen (hit : choose k s = .inl e) :
    ∃ r : Route u four pc e, choose (term p pc k) s = .inl ⟨r.dest, e.args⟩ := by
  cases k with
  | jump x => have eq : x = e := Sum.inl.inj hit; subst e; exact ⟨p pc x, rfl⟩
  | branch x y n =>
    simp only [term, choose, Sum.inl.injEq] at *
    split at hit <;> rename_i hx <;> simp only [hx, ↓reduceIte] <;>
      subst e <;> exact ⟨p pc _, rfl⟩
  | switch => exact ⟨keep .., hit⟩
  | ret | error => contradiction

theorem stopped {z : Status} (hit : choose k s = .inr z) :
    choose (term p pc k) s = .inr z := by
  cases k <;> first | exact hit | contradiction

def block (b : Block u.code.width) := { b with term := term p pc b.term }

def transform : ExecutionUnit :=
  { u.code with blocks := fun i => (u.code.blocks i).map (block p i) }

theorem well_formed : validCFG (transform p) := by
  apply FiniteUnit.valid_of_blocks
  · obtain ⟨b, hb⟩ := u.entry_block
    exact ⟨block p u.code.entry b, by simp [transform, hb]⟩
  intro i b hb f m
  obtain ⟨old, ho, rfl⟩ := Option.map_eq_some_iff.mp hb
  obtain ⟨x, hx, r, rfl⟩ := targets p i (k := old.term) m
  obtain ⟨a, ha, fit⟩ := FiniteUnit.target_block ho hx
  obtain ⟨c, hc, hp⟩ := r.staticPath.target ha
  refine ⟨block p r.dest c, by simp [transform, hc], ?_⟩
  change c.params.map u.code.width = x.args.map u.code.width
  rw [hp, fit]

def unit : FiniteUnit where
  code := transform p
  keys := u.keys
  covers := by
    intro i b hb
    obtain ⟨_, ho, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ ho
  valid := well_formed p

#print axioms uses
#print axioms targets
#print axioms chosen
#print axioms stopped
#print axioms well_formed
end Optimizer.Sir.Execution.Shortcut

namespace Optimizer.Sir.Execution.Shortcut
open SSA Dce

variable {u : FiniteUnit} {four : Bool} (p : Plan u four)
  {i j x : Nat} {ys : List Nat}

def Important (u : FiniteUnit) (x : Nat) :=
  ∀ b, u.code.blocks x = some b → b.params = [] → ¬Hidden u b

theorem Trail.avoids (path : Trail u i j) (needed : Important u x)
    (pre : Path u.code.entry (edges u) i ys) (absent : x ∉ ys) :
    ∃ zs, Path u.code.entry (edges u) j zs ∧ x ∉ zs := by
  induction path generalizing ys with
  | refl => exact ⟨_, pre, absent⟩
  | step found empty privateDefs link _ _ ih =>
    apply ih (.step pre (edge_in found link))
    intro mem
    rcases List.mem_cons.mp mem with rfl | m
    · exact needed _ found empty privateDefs
    · exact absent m

theorem expand (needed : Important u x)
    (path : Path (unit p).code.entry (edges (unit p)) j ys) (absent : x ∉ ys) :
    ∃ zs, Path u.code.entry (edges u) j zs ∧ x ∉ zs := by
  induction path with
  | start => exact ⟨[], .start, absent⟩
  | @step pc prev dst _ m ih =>
    simp only [List.mem_cons, not_or] at absent
    obtain ⟨ne, tail⟩ := absent
    obtain ⟨zs, pre, miss⟩ := ih tail
    cases h : u.code.blocks pc with
    | none => simp [edges, unit, transform, h] at m
    | some b =>
      simp only [edges, unit, transform, h, Option.map_some, Option.getD_some, block] at m
      obtain ⟨f, hf, rfl⟩ := List.mem_map.mp m
      obtain ⟨e, he, r, rfl⟩ := targets p pc hf
      exact r.staticPath.avoids needed (.step pre (edge_in h he))
        (by simp [ne, miss])

theorem dominates_important (needed : Important u x) (h : dominates u x j) :
    dominates (unit p) x j := by
  intro ys path
  apply Classical.byContradiction
  intro absent
  obtain ⟨_, orig, miss⟩ := expand p needed path absent
  exact miss (h _ orig)

theorem same_sites : sites (unit p) = sites u := by
  simp only [sites, FiniteUnit.rows, unit, transform]
  congr 1 <;> apply congrArg (fun f => u.keys.flatMap f) <;> funext pc <;>
    cases u.code.blocks pc <;> simp [block]

theorem term_defined {xs : Code u.code.width} {a : SSA.Set} {k : Terminator}
    (pc : Nat) (h : defined k xs a) : defined (term p pc k) xs a := by
  induction xs generalizing a with
  | nil => rwa [defined, uses]
  | cons _ _ ih => exact ⟨h.1, ih h.2⟩

theorem valid (h : Valid u) : Valid (Reachable.apply (unit p)) := by
  apply SSA.prune_valid
  · rw [same_sites]; exact h.unique
  intro pc b hb
  obtain ⟨old, ho, rfl⟩ := Option.map_eq_some_iff.mp hb
  apply term_defined p pc
  apply (h.scope ho).restrict
  rintro r m absent (localDef | ⟨src, a, ha, ne, dom, defn⟩)
  · exact .inl localDef
  · refine .inr ⟨src, block (u := u) p src a, by simp [unit, transform, ha], ne,
      dominates_important p ?_ dom, defn⟩
    intro c hc empty hidden
    rw [ha] at hc
    cases hc
    rcases defn with arg | inst
    · simp [empty] at arg
    · exact hidden r inst (FiniteUnit.rows_subset ho (fun _ b => Sccp.external b)
        (List.mem_filter.mpr ⟨m, decide_eq_true absent⟩))

#print axioms Trail.avoids
#print axioms expand
#print axioms dominates_important
#print axioms same_sites
#print axioms valid
end Optimizer.Sir.Execution.Shortcut

namespace Optimizer.Sir.Execution.Shortcut
open SSA Dce

def rel (u : FiniteUnit) (four : Bool) (i : Nat) (s : Frame u.code.width)
    (j : Nat) (t : Frame u.code.width) :=
  Entered u four i s ∧ ∃ v, Delay u four i s j v ∧ FrameLink (visible u) v t

variable {u : FiniteUnit} {four : Bool} (p : Plan u four)
  {pc : Nat} {b : Block u.code.width} {s t : Frame u.code.width}

theorem finish_sound (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four pc s)
    (hb : u.code.blocks pc = some b)
    (done : (body four u.code.signed b.instructions s).2.2 = none) {z : Frame u.code.width}
    (link : FrameLink (after (visible u) b.instructions)
      (body four u.code.signed b.instructions s).2.1 z) :
    ControlRel (rel u four)
      (finish u.code b.term (body four u.code.signed b.instructions s).2.1)
      (finish (transform p) (term p pc b.term) z) := by
  have use := (external_only h hb).terminal
  let v := (body four u.code.signed b.instructions s).2.1
  change ControlRel (rel u four) (finish u.code b.term v) (finish (transform p) (term p pc b.term) z)
  cases picked : choose b.term v with
  | inr code =>
    have hit := stopped p pc ((link.chosen use).trans picked)
    simp only [finish, hit, picked, transform]
    exact .exit _ link.world
  | inl e =>
    have he := choose_mem picked
    obtain ⟨route, hit⟩ := chosen p pc ((link.chosen use).trans picked)
    obtain ⟨dst, ht, _⟩ := FiniteUnit.target_block hb he
    obtain ⟨next, hn, hp⟩ := route.staticPath.target ht
    have ok : ∀ r ∈ e.args, after (visible u) b.instructions r :=
      fun _ m => use _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e, he, m⟩))
    have agree := link.edge_ok (ps := dst.params) ok
      (link.sub (b := visible u) (fun _ m => .inl m))
    simp only [finish, hit, picked, transform, ht, hn, Option.map_some, Option.bind_some,
      block, hp]
    change Option.Rel (FrameLink (visible u)) (transfer v dst.params e.args v) _ at agree
    generalize h₁ : transfer v dst.params e.args v = l,
      h₂ : transfer z dst.params e.args z = r at agree ⊢
    cases agree with
    | none => exact .exit _ link.world
    | some post =>
      have run : Took u four pc s e _ := ⟨b, dst, hb, ht, done, picked, h₁⟩
      obtain ⟨_, d⟩ := route.follows h read _ _ visit run
      exact .go ⟨.step visit run, _, d, d.link post⟩

theorem now (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four pc s)
    (link : FrameLink (visible u) s t) :
    AlignBlocks Eq (lower four u.code) (lower four (unit p).code) (rel u four) pc s pc t := by
  apply AlignBlocks.now
  all_goals
    simp only [lower, unit, transform]
    cases hb : u.code.blocks pc with
    | none => first | rfl | exact .exit _ link.world
    | some b =>
      obtain ⟨events, status, world, carry⟩ := link.same_body (external_only h hb)
        (fun _ m => read _ (FiniteUnit.rows_subset hb (fun _ b => b.instructions) m))
        four u.code.signed
      simp only [Option.map_some, block]
      first
      | exact events
      | rw [← status]
        cases stop : (body four u.code.signed b.instructions s).2.2 with
        | some => exact .exit _ world
        | none => exact finish_sound p h read visit hb stop (carry stop)

theorem trace (h : Valid u) (read : Copies.Explicit u) :
    Aligned Eq (lower four u.code) (lower four (unit p).code) := by
  refine ⟨rel u four, by simp [lower, signature, unit, transform, block, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl _
    exact ⟨.start _ _, _, .refl .., rfl, fun _ _ => rfl⟩
  rintro i a j t ⟨visit, v, d, link⟩
  induction d with
  | refl => exact now p h read visit link
  | step run silent _ _ ih =>
    exact .left (by rw [run.run, silent]) (ih (.step visit run) link)

#print axioms finish_sound
#print axioms now
#print axioms trace
end Optimizer.Sir.Execution.Shortcut

namespace Optimizer.Sir.Execution

theorem Aligned.then_related {u v w : Executable}
    (h : Aligned Eq u v) (k : Related v w) : Aligned Eq u w := by
  obtain ⟨r, hs⟩ := h
  obtain ⟨s, hk⟩ := k
  refine ⟨fun i a n c => ∃ j b, r i a j b ∧ s j b n c, hs.params.trans hk.params, ?_, ?_⟩
  · rintro m _ rfl seed
    exact ⟨_, _, hs.start _ _ rfl seed, hk.start _ _ rfl seed⟩
  rintro i a n c ⟨j, b, pre, post⟩
  have align := hs.block _ _ _ _ pre
  clear pre
  induction align generalizing n c with
  | @now i a j b events ctrl =>
    obtain ⟨more, last⟩ := hk.block _ _ _ _ post
    refine .now (events.trans more) ?_
    generalize (u.runBlock i a).2 = l, (v.runBlock j b).2 = m,
      (w.runBlock n c).2 = q at *
    cases ctrl with
    | exit _ same =>
      cases last with | exit _ eq => exact .exit _ (same.trans eq)
    | go mid =>
      cases last with | go endRel => exact .go ⟨_, _, mid, endRel⟩
  | @pack i a j b l steps ctrl =>
    obtain ⟨more, last⟩ := hk.block _ _ _ _ post
    refine .pack (c := l) (more ▸ steps) ?_
    generalize (v.runBlock j b).2 = m, (w.runBlock n c).2 = q at *
    cases ctrl with
    | exit _ same =>
      cases last with | exit _ eq => exact .exit _ (same.trans eq)
    | go mid =>
      cases last with | go endRel => exact .go ⟨_, _, mid, endRel⟩
  | left step _ ih => exact .left step (ih _ _ post)
  | @right i a j b y d step _ ih =>
    obtain ⟨events, ctrl⟩ := hk.block _ _ _ _ post
    rw [step] at events ctrl
    generalize hw : w.runBlock n c = out at *
    obtain ⟨es, result⟩ := out
    change [] = es at events
    subst es
    cases ctrl with
    | go next => exact .right hw (ih _ _ next)

namespace Shortcut
open SSA Dce

variable {u : FiniteUnit} {four : Bool} (p : Plan u four)

def optimize : FiniteUnit :=
  if (instructions u).any (fun i => (info i).readsAll) then u
  else Dce.apply (Reachable.apply (unit p))

theorem sound (h : Valid u) : Aligned Eq (lower four u.code) (lower four (optimize p).code) := by
  unfold optimize
  split
  · exact (Related.refl _).aligned
  · rename_i clean
    have read : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    exact ((trace p h read).then_related (Reachable.unit_sound (unit p) four)).then_related
      (Dce.unit_sound (Reachable.apply (unit p)) four)

theorem preserves (h : Valid u) : Valid (optimize p) := by
  unfold optimize
  split
  · exact h
  · exact SSA.dce (valid p h)

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → FiniteUnit)
    (valid : ∀ a, Valid (units a)) (routes : ∀ a, Plan (units a) four) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).code)
      (roots.map fun a => (optimize (routes a)).code) :=
  equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl, fun i {_ _} => congrArg i.drive, fun {_ _} => congrArg view⟩
    fun a => sound (routes a) (valid a)

#print axioms Aligned.then_related
#print axioms sound
#print axioms preserves
#print axioms all_inputs
end Shortcut
end Optimizer.Sir.Execution
