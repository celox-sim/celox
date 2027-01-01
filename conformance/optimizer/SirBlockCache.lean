import SirTypedPipeline

/- Loaded is a fact about the result of a Load in the current mode.
   Stored records the full memory value. They differ on a narrow
   two-state read from memory containing masked bits. -/
namespace Optimizer.Sir.Execution.BlockCache
open SSA Dce Projected
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {s : Frame w} {a : SSA.Set}
  {i : Instruction w}

structure Entry extends Hoist.Key where
  fromLoad : Bool

namespace Entry
variable (e : Entry)

def value (four : Bool) (m : Memory) (n : Nat) :=
  e.toKey.value (if e.fromLoad then four else true) m n

def Valid (four : Bool) (a : SSA.Set) (s : Frame w) :=
  a e.reg ∧ val s e.reg = ⟨w e.reg, e.value four s.world (w e.reg)⟩

theorem regs (h : e.Valid four a s) :
    s.regs e.reg = e.value four s.world (w e.reg) := by
  have hv := h.2
  simp only [val, Value.mk.injEq, heq_eq_eq] at hv
  exact hv.2

def keep (i : Instruction w) :=
  (info i).dst != some e.reg && e.safe (w e.reg) i

theorem unchanged (ok : e.safe (w e.reg) i) :
    e.value four (execute four sg i s).2.1.world (w e.reg) =
    e.value four s.world (w e.reg) := by
  cases i with
  | localOp op =>
    cases op with
    | other extra =>
      cases extra with
      | region => contradiction
      | _ => rfl
    | _ => rfl
  | store | observedStore | commit => exact e.separate ok _
  | effect => contradiction
  | _ => rfl

theorem kept (h : e.Valid four a s) (ok : e.keep i) :
    e.Valid four (afterDef a i) (execute four sg i s).2.1 := by
  simp only [keep, Bool.and_eq_true, bne_iff_ne] at ok
  refine ⟨Or.inl h.1, ?_⟩
  rw [keeps _ _ _ _ (e.explicit ok.2) ok.1, e.unchanged ok.2, h.2]

end Entry

def remember (w : Nat → Nat) (publication : Bool) : Instruction w → List Entry
  | .load r x k => [⟨⟨x,k,r⟩,cacheOrigin true publication⟩]
  | .store x k n r _ | .observedStore x k n r .. =>
    if 0 < n ∧ w r = n then [⟨⟨x,k,r⟩,cacheOrigin false publication⟩] else []
  | _ => []

def update (publication : Bool) (es : List Entry) (i : Instruction w) :=
  remember w publication i ++ es.filter (fun e => e.keep i)

def Tracks (four : Bool) (t : List Entry) (a : SSA.Set) (s : Frame w) :=
  ∀ e ∈ t, e.Valid four a s

theorem remembered {publication : Bool} {e : Entry} (use : ∀ r ∈ required i, a r) (hit : e ∈ remember w publication i) :
    e.Valid four (afterDef a i) (execute four sg i s).2.1 := by
  cases i with
  | load r x k =>
    simp only [remember, List.mem_singleton] at hit
    subst e
    refine ⟨Or.inr rfl,?_⟩
    simp [execute, val, cache_origin, Entry.value, Hoist.Key.value, write]
  | store x k n r _ | observedStore x k n r _ _ _ =>
    simp only [remember] at hit
    split at hit
    · next size =>
      simp only [List.mem_singleton] at hit
      subst e
      have avail : a r := by
        apply use
        cases n <;> simp_all [required,info,effect]
      obtain ⟨_,rfl⟩ := size
      refine ⟨Or.inl avail, ?_⟩
      simp [val, execute, cache_origin, Entry.value, Hoist.Key.value, load_store]
    · contradiction
  | _ => simp [remember] at hit

theorem next (publication : Bool) {t : List Entry} (h : Tracks four t a s) (use : ∀ r ∈ required i, a r) :
    Tracks four (update publication t i) (afterDef a i) (execute four sg i s).2.1 := by
  intro e hit
  rcases List.mem_append.mp hit with new | old
  · exact remembered use new
  · obtain ⟨has,ok⟩ := List.mem_filter.mp old
    exact e.kept (h e has) ok

#print axioms Entry.kept
#print axioms remembered
#print axioms next
end Optimizer.Sir.Execution.BlockCache

namespace Optimizer.Sir.Execution.BlockCache
open SSA Dce Projected
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {s : Frame w} {a : SSA.Set}
  {x k n d : Nat} {env : Known.Env} {t : List Entry} {e : Entry}

theorem exact (h : e.Valid four a s) (facts : Known.Holds env s)
    (same : w e.reg = w d) (ok : cacheLoad e.fromLoad four (w e.reg) (some (env e.reg).known)) :
    castWord (w d) (sg e.reg) (s.regs e.reg) =
    Partial.loaded four (load s.world e.addr e.offset (w d)) := by
  have unmasked : (env e.reg).known → (s.regs e.reg).mask = 0 := Known.unmasked facts
  rw [e.regs h] at unmasked ⊢
  rw [← same]
  simp only [Entry.value, Hoist.Key.value, cache_load, forward_planes,
    Option.getD_some, Partial.loaded] at unmasked ok ⊢
  cases source : e.fromLoad
  · by_cases small : w e.reg ≤ 64
    · cases four
      · simp [source, Nat.not_lt.mpr small] at ok
        simp [source, ok] at unmasked
        simp [castWord, small, unmasked]
      · simp [castWord]
    · simp [small,castWord]
  · simp [castWord]

theorem slice (h : e.Valid four a s) (src : e.fromLoad) (lo : e.offset ≤ k)
    (hi : k+n ≤ e.offset+w e.reg) (planes : sameLoadPlanes four (w e.reg) n) :
    Sccp.cut n (k - e.offset) (s.regs e.reg) =
    Partial.loaded four (load s.world e.addr k n) := by
  have read : s.regs e.reg =
      Partial.loaded four (load s.world e.addr e.offset (w e.reg)) := by
    rw [e.regs h]
    simp only [Entry.value,src,ite_true,Hoist.Key.value,Partial.loaded]
  apply Partial.same_word
  intro j lt
  have bound : k - e.offset + j < w e.reg := by omega
  rw [Packing.cut_bit _ _ lt, read, Partial.loaded_bit, load_bit _ _ _ bound,
    Packing.planes planes, Partial.loaded_bit, load_bit _ _ _ lt,
    show e.offset + (k - e.offset + j) = k+j by omega]

theorem raw (h : e.Valid four a s) (ok : cacheCommit e.fromLoad four (w e.reg)) :
    s.regs e.reg = load s.world e.addr e.offset (w e.reg) := by
  rw [e.regs h]
  cases source : e.fromLoad
  · simp [Entry.value, Hoist.Key.value, source]
  · cases four
    · simp [cache_commit, source] at ok
      simp [Entry.value, Hoist.Key.value, source, Nat.not_le.mpr ok]
    · simp [Entry.value, Hoist.Key.value]

/-- A Commit copies both planes, even when a normal read would suppress
    the mask. It reports one observation of the newly published range. -/
theorem replay (h : e.Valid four a s) (ok : cacheCommit e.fromLoad four (w e.reg))
    (pos : 0 < w e.reg) (dst : Nat) (tr : List Trigger) :
    execute four sg (.observedStore dst e.offset (w e.reg) e.reg (Nat.le_refl _) tr []) s =
    execute four sg (.commit e.addr dst e.offset (w e.reg) tr) s := by
  have mem :
      store s.world dst e.offset (w e.reg) (unpack (s.regs e.reg)) =
      store s.world dst e.offset (w e.reg) (fun i => s.world e.addr (e.offset+i)) := by
    funext y j
    simp only [store]
    split
    · next inside =>
      rw [raw h ok, load_bit _ _ _ (show j - e.offset < w e.reg by omega)]
    · rfl
  simp [execute,mem,storeEvents,Nat.ne_of_gt pos]

#print axioms exact
#print axioms slice
#print axioms raw
#print axioms replay
end Optimizer.Sir.Execution.BlockCache

namespace Optimizer.Sir.Execution.BlockCache
open SSA Dce Projected
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {s : Frame w} {a : SSA.Set}

inductive Action where
  | subsume (combined : Bool)
  | eliminate

/-- A wider read must dominate the requested interval. The second
    scan admits only exact register aliases and full commit sources.
    Additional type, offset and profitability checks may remove hits. -/
structure Policy where
  alias : Nat → Nat → Bool
  wider : Nat → Nat → Bool
  logic : Nat → Bool

abbrev Cache := List Entry × Known.Env

def fits (combined four : Bool) (src dst : Nat) :=
  if combined then decide (src ≤ 64) && decide (dst ≤ src)
  else cacheSlice four src dst

theorem same_planes {combined : Bool} {src dst : Nat} (h : fits combined four src dst) :
    sameLoadPlanes four src dst := by
  unfold fits at h
  split at h
  · simp only [Bool.and_eq_true,decide_eq_true_eq] at h
    simp [load_planes,h.1,Nat.le_trans h.2 h.1]
  · rw [cache_slice] at h
    exact (Bool.and_eq_true_iff.mp h).2

def edit (four : Bool) (p : Policy) (t : Cache) : Action → Instruction w → Instruction w
  | .subsume combined, .load d x k =>
    match t.1.find? (fun e => e.addr == x && e.fromLoad && p.wider d e.reg &&
        decide (e.offset ≤ k) && decide (k+w d ≤ e.offset+w e.reg) &&
        fits combined four (w e.reg) (w d)) with
    | none => .load d x k
    | some e => .pureOp d [e.reg] fun _ _ vs =>
      match vs with
      | [v] => Sccp.cut (w d) (k - e.offset) v.word
      | _ => ⟨0,0⟩
  | .eliminate, .load d x k =>
    match t.1.find? (fun e => e.addr == x && e.offset == k && w e.reg == w d &&
        p.alias d e.reg && cacheLoad e.fromLoad four (w e.reg) (some (t.2 e.reg).known)) with
    | none => .load d x k
    | some e => .localOp (.ident d e.reg)
  | .eliminate, .commit x dst k n tr =>
    match t.1.find? (fun e => e.addr == x && e.offset == k && p.logic e.reg &&
        cacheCommit e.fromLoad four (w e.reg)) with
    | none => .commit x dst k n tr
    | some e =>
      if 0 < n ∧ n = w e.reg then
        .observedStore dst k (w e.reg) e.reg (Nat.le_refl _) tr []
      else .commit x dst k n tr
  | _, i => i

def Valid (four : Bool) (t : Cache) (a : SSA.Set) (s : Frame w) :=
  Tracks four t.1 a s ∧ Known.Holds t.2 s

theorem dest (act : Action) (p : Policy) (t : Cache) (i : Instruction w) :
    (info (edit four p t act i)).dst = (info i).dst := by
  cases act <;> cases i <;> try rfl
  all_goals simp only [edit]; split <;> first | rfl | split <;> rfl

theorem correct {t : Cache} (h : Valid four t a s) (act : Action) (p : Policy)
    (i : Instruction w) (use : ∀ r ∈ required i, a r) :
    execute four sg (edit four p t act i) s = execute four sg i s ∧
    (∀ r ∈ required (edit four p t act i), a r) := by
  cases act <;> cases i <;> try exact ⟨rfl,use⟩
  · rename_i d x k
    simp only [edit]
    split
    · exact ⟨rfl,use⟩
    · rename_i e hit
      have hv := h.1 e (List.mem_of_find?_eq_some hit)
      have ok := List.find?_some hit
      simp only [Bool.and_eq_true,beq_iff_eq,decide_eq_true_eq] at ok
      obtain ⟨⟨⟨⟨⟨rfl,src⟩,_⟩,lo⟩,hi⟩,planes⟩ := ok
      refine ⟨?_,by simpa [required,info,pureDef] using hv.1⟩
      have eq := slice hv src lo hi (same_planes planes)
      simp only [execute,operands,List.map_cons,List.map_nil,eq]
      rfl
  · rename_i d x k
    simp only [edit]
    split
    · exact ⟨rfl,use⟩
    · rename_i e hit
      have hv := h.1 e (List.mem_of_find?_eq_some hit)
      have ok := List.find?_some hit
      simp only [Bool.and_eq_true,beq_iff_eq] at ok
      obtain ⟨⟨⟨⟨rfl,rfl⟩,size⟩,_⟩,planes⟩ := ok
      refine ⟨?_,by simpa [required,info,pureDef] using hv.1⟩
      have eq := BlockCache.exact (sg := sg) hv h.2 size planes
      simp only [execute,Sir.step,eq]
      rfl
  · rename_i x dst k n tr
    simp only [edit]
    split
    · exact ⟨rfl,use⟩
    · rename_i e hit
      split
      · next ready =>
        have hv := h.1 e (List.mem_of_find?_eq_some hit)
        have ok := List.find?_some hit
        simp only [Bool.and_eq_true,beq_iff_eq] at ok
        obtain ⟨⟨⟨rfl,rfl⟩,_⟩,planes⟩ := ok
        obtain ⟨pos,rfl⟩ := ready
        refine ⟨replay hv planes pos _ _, ?_⟩
        intro r used
        simp only [required] at used
        split at used <;> try contradiction
        simp [info,effect] at used
        exact used.symm ▸ hv.1
      · exact ⟨rfl,use⟩

#print axioms same_planes
#print axioms dest
#print axioms correct
end Optimizer.Sir.Execution.BlockCache

namespace Optimizer.Sir.Execution.BlockCache
open SSA Dce
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {s : Frame w} {a : SSA.Set}

/-- Retaining aliases as Ident until copy propagation lets the proof
    distinguish checking the cache from substituting into successor blocks.
    Record a successful publication under its destination as a Stored entry. -/
def publishes : Instruction w → Bool
  | .commit .. => true
  | _ => false

def record (four : Bool) (act : Action) (p : Policy) (t : Cache) (i : Instruction w) :=
  match i with
  | .commit .. => edit four p t act i
  | _ => i

theorem record_ok {t : Cache} (h : Valid four t a s) (act : Action) (p : Policy)
    (i : Instruction w) (use : ∀ r ∈ required i, a r) :
    execute four sg (record four act p t i) s = execute four sg i s ∧
    (∀ r ∈ required (record four act p t i), a r) ∧
    (info (record four act p t i)).dst = (info i).dst := by
  cases i with
  | commit =>
    have pair := correct (sg := sg) h act p _ use
    exact ⟨pair.1,pair.2,dest act p t _⟩
  | _ => exact ⟨rfl,use,rfl⟩

def scan (four : Bool) (act : Action) (p : Policy) (w : Nat → Nat) (sg : Nat → Bool) :
    Scan w sg Cache four where
  empty := ([], fun _ => .unknown)
  advance t i := (update (publishes i) t.1 (record four act p t i), Known.advance four t.2 i)
  rewrite t := edit four p t act
  valid := Valid four
  start _ _ := ⟨by simp [Tracks], fun _ => trivial⟩
  dest := dest act p
  step := by
    intro t a s i h use
    have pair := correct (sg := sg) h act p i use
    refine ⟨pair.1,pair.2,?_,Known.next h.2 i sg four⟩
    obtain ⟨eq,ok,defines⟩ := record_ok (sg := sg) h act p i use
    have post := next (sg := sg) (publishes i) h.1 ok
    unfold afterDef at post
    rw [eq,defines] at post
    exact post

def rule (four : Bool) (act : Action) (p : Policy) : Change.Rule four where
  rewrite u _ xs :=
    let f := scan four act p u.width u.signed
    f.run f.empty xs
  correct u _ _ := (scan four act p u.width u.signed).correct _

theorem all_inputs (four : Bool) (act : Action) (p : Policy) (u : FiniteUnit) :
    lower four ((rule four act p).apply u).code = lower four u.code ∧
    (SSA.Valid u → SSA.Valid ((rule four act p).apply u)) :=
  ⟨(rule four act p).lower_eq _,(rule four act p).valid⟩

#print axioms record_ok
#print axioms all_inputs
end Optimizer.Sir.Execution.BlockCache

/- Coalescing static loads can introduce several wider reads before
   replacing the original destinations with slices. Separate insertion
   from the range and visibility checks for replacing a use. -/
namespace Optimizer.Sir.Execution.BlockCache.Prefetch
open SSA Dce
variable {w : Nat → Nat} {u : FiniteUnit} {s t : Frame w} {live : Live}

abbrev Plan := Nat → Nat → List Hoist.Key

def add (w : Nat → Nat) (live : Live) (xs : List Hoist.Key) : Code w :=
  xs.filterMap fun e => if live e.reg then none else some (.load e.reg e.addr e.offset)

def build (live : Live) (plan : Nat → List Hoist.Key) : Nat → Code w → Code w
  | _, [] => []
  | i, x :: xs => add w live (plan i) ++ x :: build live plan (i+1) xs

theorem entry {i : Instruction w} {ps : List Hoist.Key} (h : i ∈ add w live ps) :
    Covered live (info i) ∧ (info i).keep live = false := by
  obtain ⟨e,_,eq⟩ := List.mem_filterMap.mp h
  split at eq
  · contradiction
  · next fresh =>
    cases eq
    refine ⟨⟨fun _ _ m => by contradiction,by intro h; contradiction⟩,?_⟩
    simp [info,pureDef,Info.keep,Projected.sirKeep,fresh]

theorem erased (plan : Nat → List Hoist.Key) (j : Nat) (xs : Code w)
    (ready : ∀ i ∈ xs, Covered live (info i)) :
    (∀ i ∈ build live plan j xs, Covered live (info i)) ∧
    sweep live (build live plan j xs) = sweep live xs := by
  induction xs generalizing j with
  | nil => exact ⟨ready,rfl⟩
  | cons x xs ih =>
    obtain ⟨cov,eq⟩ := ih (j+1) (fun _ m => ready _ (List.mem_cons_of_mem _ m))
    constructor
    · intro i hit
      rcases List.mem_append.mp hit with new | old
      · exact (entry new).1
      · rcases List.mem_cons.mp old with rfl | rest
        · exact ready _ List.mem_cons_self
        · exact cov _ rest
    · have empty : sweep live (add w live (plan j)) = [] :=
        List.filter_eq_nil_iff.mpr (fun _ h => by simp [(entry h).2])
      unfold sweep at *
      simp only [build,List.filter_append,empty,List.nil_append,List.filter_cons,eq]

theorem body_eq (plan : Nat → List Hoist.Key) (xs : Code w)
    (ready : ∀ i ∈ xs, Covered live (info i)) (four : Bool) (sg : Nat → Bool)
    (h : Agree live s t) :
    Match live (body four sg xs s) (body four sg (build live plan 0 xs) t) := by
  obtain ⟨cov,eq⟩ := erased plan 0 xs ready
  obtain ⟨events,post,stop⟩ := body_sound four sg xs h ready
  have other := body_sound four sg _ (show Agree live t t from ⟨rfl,fun _ _ => rfl⟩) cov
  rw [eq] at other
  obtain ⟨ev,after,done⟩ := other
  exact ⟨events.trans ev.symm,⟨post.world.trans after.world.symm,
    fun r l => (post.regs r l).trans (after.regs r l).symm⟩,stop.trans done.symm⟩

#print axioms entry
#print axioms erased
#print axioms body_eq
end Optimizer.Sir.Execution.BlockCache.Prefetch

/- Block edits can insert fresh temporaries and remove dead destinations.
   Use one relation for every visit, even on a back edge after an early exit. -/
namespace Optimizer.Sir.Execution.BlockRewrite
open SSA Dce
variable {u : FiniteUnit} {four : Bool}

abbrev Edit (u : FiniteUnit) := Nat → Block u.code.width → Code u.code.width

def block (f : Edit u) (pc : Nat) (b : Block u.code.width) :=
  { b with instructions := f pc b }

def rewrite (u : FiniteUnit) (f : Edit u) : ExecutionUnit := { u.code with
  blocks := fun pc => (u.code.blocks pc).map (block (u := u) f pc) }

def unit (u : FiniteUnit) (f : Edit u) : FiniteUnit where
  code := rewrite u f
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨_,h,_⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ h
  valid := by
    have same : layout (rewrite u f) = layout u.code := by
      funext pc
      simp only [layout,rewrite,Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact u.valid

def Valid (u : FiniteUnit) (four : Bool) (f : Edit u) :=
  ∀ {pc b}, u.code.blocks pc = some b → ∀ {s t : Frame u.code.width}, Agree (Unused.marked u) s t →
    Match (Unused.marked u) (body four u.code.signed b.instructions s)
      (body four u.code.signed (f pc b) t)

variable {f : Edit u}

theorem finish_eq (f : Edit u) (k : Terminator) (s : Frame u.code.width) :
    finish (rewrite u f) k s = finish (Unused.unit u) k s := by
  simp only [finish,rewrite,Unused.unit]
  cases choose k s with
  | inr => rfl
  | inl e =>
    simp only
    cases u.code.blocks e.target <;> simp [block,Unused.block]
    rename_i b
    cases transfer s b.params e.args s <;> rfl

theorem sound (ok : Valid u four f) :
    Related (lower four u.code) (lower four (unit u f).code) := by
  refine ⟨Unused.rel u,by simp [lower,signature,unit,rewrite,block,Option.map_map,Function.comp_def],
    by rintro _ _ rfl _; exact ⟨rfl,rfl,fun _ _ => rfl⟩,?_⟩
  rintro i s _ t ⟨rfl,h⟩
  simp only [lower,unit,rewrite]
  cases hb : u.code.blocks i with
  | none => exact ⟨rfl,.exit _ h.world⟩
  | some b =>
    obtain ⟨events,post,stop⟩ := ok hb h
    refine ⟨events,?_⟩
    simp only [Option.map_some,block,stop]
    cases (body four u.code.signed (f i b) t).2.2 with
    | some => exact .exit _ post.world
    | none =>
      have endState := Unused.finish_ok hb post
      rw [← finish_eq (u := u) f] at endState
      exact endState

def apply (u : FiniteUnit) (f : Edit u) := if SSA.check (unit u f) then unit u f else u

theorem result (ok : Valid u four f) (h : SSA.Valid u) :
    SSA.Valid (apply u f) ∧ Related (lower four u.code) (lower four (apply u f).code) := by
  unfold apply
  split
  · next yes => exact ⟨check_iff.mp yes,sound ok⟩
  · exact ⟨h,.refl _⟩

#print axioms finish_eq
#print axioms sound
#print axioms result
end Optimizer.Sir.Execution.BlockRewrite

namespace Optimizer.Sir.Execution.BlockCache.Prefetch
open SSA Dce
variable {u : FiniteUnit}

def edit (plan : Plan) (u : FiniteUnit) : BlockRewrite.Edit u :=
  fun pc b => build (Unused.marked u) (plan pc) 0 b.instructions

def apply (plan : Plan) (u : FiniteUnit) := BlockRewrite.apply u (edit plan u)

theorem result (plan : Plan) (four : Bool) (h : SSA.Valid u) :
    SSA.Valid (apply plan u) ∧ Related (lower four u.code) (lower four (apply plan u).code) := by
  apply BlockRewrite.result _ h
  intro pc b hb s t agree
  exact body_eq (plan pc) b.instructions (Unused.coverage hb) four u.code.signed agree

#print axioms result
end Optimizer.Sir.Execution.BlockCache.Prefetch

namespace Optimizer.Sir.Execution.Process
variable {four : Bool}

def phase (op : Pipeline.Phase) (u : Checked) : Edit four u :=
  ⟨⟨Pipeline.transform four op u.val,SSA.pipeline u.property four [op]⟩,
   (Pipeline.unit_sound four op u.val).aligned⟩

def copies (u : Checked) : Edit four u :=
  ⟨⟨Copies.optimize u.property,Copies.preserves u.property⟩,
   (Copies.sound u.property four).aligned⟩

end Optimizer.Sir.Execution.Process

namespace Optimizer.Sir.Execution.BlockCache
open Projected Process
variable {α V : Type} {four : Bool}

structure Options (α : Type) where
  loads : α → FiniteUnit → Prefetch.Plan
  stores : α → FiniteUnit → Coalesce.Plan
  policy : α → FiniteUnit → Policy

def wider (o : Options α) : Process.Action α four := fun a u =>
  let plan := o.loads a u.val
  let ok := Prefetch.result plan four u.property
  ⟨⟨Prefetch.apply plan u.val,ok.1⟩,ok.2.aligned⟩

def reuse (o : Options α) (act : Action) : Process.Action α four := fun a u =>
  let p := o.policy a u.val
  let ok := all_inputs four act p u.val
  ⟨⟨(rule four act p).apply u.val,ok.2 u.property⟩,(show Related _ _ from
    by rw [ok.1]; exact .refl _).aligned⟩

def expand (o : Options α) : BlockStep → List (Process.Action α four)
  | .combine => [wider o, reuse o (.subsume true)]
  | .stores => [fun a u => phase (.coalesceStores (o.stores a u.val)) u]
  | .subsume => [reuse o (.subsume false)]
  | .eliminate => [reuse o .eliminate]
  | .aliases => [fun _ => copies]
  | .schedule limit => [fun _ => phase (.reschedule limit)]

def stages (o : Options α) (skip : Bool) : List (Process.Action α four) :=
  (blockOrder skip).flatMap (expand o)

theorem delayed (o : Options α) (p : Family α) :
    Process.execute (stages (four := four) o false) p =
      Process.apply (four := four) (fun _ => phase (.reschedule 8))
        (Process.execute (stages (four := four) o true) p) := by
  rw [stages,stages,block_order,block_order]
  rfl

theorem optimize_blocks (o : Options α) (skip : Bool) (roots : Roots α)
    (p : Family α) (view : Memory → V) :
    let q := Process.execute (stages (four := four) o skip) p
    (∀ a, signature (p a).val.code = signature (q a).val.code ∧ SSA.Valid (q a).val) ∧
    Equivalent four view (program roots p) (program roots q) := by
  obtain ⟨args,obs⟩ := Process.preserves (stages (four := four) o skip) p roots view
  exact ⟨fun a => ⟨args a,(Process.execute (stages (four := four) o skip) p a).property⟩,obs⟩

#print axioms delayed
#print axioms optimize_blocks
end Optimizer.Sir.Execution.BlockCache

namespace Optimizer.Sir.Execution.BlockCache.Examples
open SSA Dce

private def widths (r : Nat) := if r = 8 then 65 else if r = 9 then 64 else 1
private def allow : Policy := ⟨fun _ _ => true, fun _ _ => true, fun _ => true⟩

private def names (four : Bool) (act : Action) (xs : Code widths) :=
  let f := scan four act allow widths (fun _ => false)
  (f.run f.empty xs).map (fun i => (info i).uses)

theorem boundary : names false (.subsume false)
    [.load 8 3 0,.load 1 3 64,.load 9 4 0,.load 2 4 63] = [[],[],[],[9]] := by decide

theorem both_planes : names true (.subsume false)
    [.load 8 3 0,.load 1 3 64,.load 9 4 0,.load 2 4 63] = [[],[8],[],[9]] := by decide

theorem caller_mask : names false .eliminate
    [.store 2 0 1 0 (by decide),.load 1 2 0,.load 2 2 0] = [[0],[],[1]] := by decide

theorem no_drop : names false .eliminate [.load 1 2 0,.commit 2 3 0 1 [(7,1)]] =
    [[],[]] := by decide

theorem replayed : names true .eliminate [.load 1 2 0,.commit 2 3 0 1 [(7,1)],.load 2 3 0] =
    [[],[1],[1]] := by decide

theorem from_store : names false .eliminate
    [.store 2 3 1 0 (by decide),.commit 2 3 3 1 [(7,1)],.load 2 3 3] =
    [[0],[0],[]] := by decide

theorem adjacent : names true .eliminate
    [.load 1 2 0,.store 2 1 1 0 (by decide),.load 2 2 0,
      .store 2 0 1 0 (by decide),.load 3 2 0] = [[],[0],[1],[0],[0]] := by decide

private def input : FiniteUnit where
  code := ⟨widths, fun _ => false, 0, fun pc =>
    if pc = 0 then some ⟨[],[.load 1 3 0,.load 2 3 63,.runtimeEvent 45 [1,2]], .ret⟩
    else none⟩
  keys := [0]
  covers := by intro pc b hb; dsimp only at hb; split at hb <;> simp_all
  valid := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps k h e m
    simp only [layout] at h
    split at h <;> simp at h
    obtain ⟨_,rfl⟩ := h
    contradiction

private def plan (r : Nat) : Prefetch.Plan :=
  fun _ k => if k = 0 then [⟨3,0,r⟩] else []

theorem grouped (four : Bool) :
    let v := Prefetch.apply (plan 9) input
    let t := (rule four (.subsume true) allow).apply v
    ((t.code.blocks 0).map fun b => b.instructions.map (fun i => (info i).uses)) =
      some [[],[9],[9],[1,2]] := by cases four <;> decide

theorem in_use : ((Prefetch.apply (plan 1) input).code.blocks 0).map
    (fun b => written b.instructions) = some [1,2] := by decide

#print axioms boundary
#print axioms both_planes
#print axioms caller_mask
#print axioms no_drop
#print axioms replayed
#print axioms from_store
#print axioms adjacent
#print axioms grouped
#print axioms in_use
end Optimizer.Sir.Execution.BlockCache.Examples
