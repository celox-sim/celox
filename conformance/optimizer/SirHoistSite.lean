import SirJumps
import SirOutcomeEmit
import SirSSACheck
import SirSelection

/- Reuse a load at the end of a predecessor if no instruction in
   the intervening suffix invalidates the register or its memory range. -/
namespace Optimizer.Sir.Execution.Hoist
open SSA Dce

structure Key where
  addr : Nat
  offset : Nat
  reg : Nat

namespace Key
variable {w : Nat → Nat} (k : Key) {i : Instruction w} {xs : Code w}

def value (four : Bool) (m : Memory) (n : Nat) : Word n :=
  let x := load m k.addr k.offset n
  if four then x else if n ≤ 64 then ⟨x.payload, 0⟩ else x

def Holds (four : Bool) (s : Frame w) :=
  val s k.reg = ⟨w k.reg, k.value four s.world (w k.reg)⟩

def apart (n a off width : Nat) :=
  !Projected.accessOverlaps (k.addr == a) (some k.offset) n off width

def safe (n : Nat) : Instruction w → Bool
  | .store a off width .. | .observedStore a off width .. | .commit _ a off width .. =>
    k.apart n a off width
  | .effect .. => false
  | i => !(info i).readsAll

def found : Instruction w → Bool
  | .load d a off => d == k.reg && a == k.addr && off == k.offset
  | _ => false

def update (present : Bool) (i : Instruction w) :=
  k.found i || (present && (info i).dst != some k.reg && k.safe (w k.reg) i)

def cached (xs : Code w) := xs.foldl k.update false

theorem separate {m : Memory} {a off width n} {f : Nat → Cell} (ok : k.apart n a off width)
    (four : Bool) : k.value four (store m a off width f) n = k.value four m n := by
  unfold value
  rw [load_eq_of_cells (n := m) (a := k.addr) (k := k.offset) (size := n) (by
    intro j lo hi
    unfold store
    split
    · next hit =>
      have alias := (Projected.access_overlaps (k.addr == a) k.offset n off width).mpr
        ⟨beq_iff_eq.mpr hit.1, j, lo, hi, hit.2⟩
      simp [apart, alias] at ok
    · rfl)]

theorem unchanged (ok : k.safe (w k.reg) i) (four : Bool) (sg : Nat → Bool) (s : Frame w) :
    k.value four (execute four sg i s).2.1.world (w k.reg) =
      k.value four s.world (w k.reg) := by
  cases i with
  | localOp op =>
    cases op with
    | other extra =>
      cases extra with
      | region => contradiction
      | _ => rfl
    | _ => rfl
  | store | observedStore | commit => exact k.separate ok _
  | effect => contradiction
  | _ => rfl

theorem explicit (h : k.safe (w k.reg) i) : (info i).readsAll = false := by
  cases i with
  | localOp => simpa [safe] using h
  | _ => rfl

theorem advance {present : Bool} (four : Bool) (sg : Nat → Bool) {s : Frame w}
    (prev : present → k.Holds four s) (ok : k.update present i) :
    k.Holds four (execute four sg i s).2.1 := by
  rcases Bool.or_eq_true_iff.mp ok with load | valid
  · cases i with
    | load d a off =>
      simp only [found, Bool.and_eq_true, beq_iff_eq] at load
      obtain ⟨⟨rfl, rfl⟩, rfl⟩ := load
      simp [Holds,val,execute,write,value]
    | _ => contradiction
  · simp only [Bool.and_eq_true, bne_iff_ne] at valid
    unfold Holds
    rw [keeps _ _ _ _ (k.explicit valid.2) valid.1.2, k.unchanged valid.2, prev valid.1.1]

theorem run {present : Bool} (four : Bool) (sg : Nat → Bool) {s : Frame w}
    (prev : present → k.Holds four s) (hit : xs.foldl k.update present = true)
    (finished : (body four sg xs s).2.2 = none) : k.Holds four (body four sg xs s).2.1 := by
  induction xs generalizing present s with
  | nil => exact prev hit
  | cons i xs ih =>
    have next := k.advance (i := i) four sg prev
    simp only [body] at finished ⊢
    cases step : execute four sg i s with
    | mk es result =>
      obtain ⟨state,status⟩ := result
      rw [step] at next finished
      cases status with
      | some => contradiction
      | none => exact ih next hit finished

theorem source {present : Bool} (hit : xs.foldl k.update present = true) :
    present = true ∨ k.reg ∈ written xs := by
  induction xs generalizing present with
  | nil => exact .inl hit
  | cons i xs ih =>
    rcases ih hit with first | later
    · rcases Bool.or_eq_true_iff.mp first with load | valid
      · right
        apply List.mem_filterMap.mpr
        refine ⟨i,List.mem_cons_self,?_⟩
        cases i with
        | load => simp [found] at load; exact congrArg some load.1.1
        | _ => contradiction
      · exact .inl (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp valid).1).1
    · exact .inr (((List.Sublist.cons i (.refl xs)).filterMap _).subset later)

theorem cached_reg (hit : k.cached xs) : k.reg ∈ written xs :=
  (k.source (present := false) (xs := xs) hit).resolve_left (by decide)

#print axioms separate
#print axioms advance
#print axioms run
#print axioms cached_reg
end Key
end Optimizer.Sir.Execution.Hoist

namespace Optimizer.Sir.Execution.Hoist
open SSA Dce

/-- A common address, two result names and the name to use in the
    predecessor. Width and signedness come from the current unit. -/
structure Site extends Key where
  pred : Nat
  yes : Nat
  no : Nat
  left : Nat
  right : Nat
  fresh : Bool

namespace Site

def arm (p : Site) (i : Nat) := i == p.yes || i == p.no
def out (p : Site) (i : Nat) := if i = p.yes then p.left else p.right
def replaced (p : Site) (r : Nat) := r == p.left || r == p.right
def name (p : Site) (x : Nat) := if p.replaced x then p.reg else x

theorem marked (p : Site) (i : Nat) : p.replaced (p.out i) := by
  unfold out
  split <;> simp [replaced]

theorem idempotent (p : Site) (r : Nat) : p.name (p.name r) = p.name r := by
  simp only [name]
  split <;> simp_all

variable {u : FiniteUnit} {p : Site} {i j x : Nat}

/-- Only static, matching loads qualify. All incoming edges to either
    arm must pass through the same block, including on back edges. -/
structure Ready (u : FiniteUnit) (p : Site) : Prop where
  keys : u.keys.Nodup
  separate : p.yes ≠ p.no
  entry : p.arm u.code.entry = false
  self : p.arm p.pred = false
  origin : ∀ i j, i ∈ edges u j → p.arm i → j = p.pred
  source : ∃ b, u.code.blocks p.pred = some b ∧
    (if p.fresh then p.reg ∉ sites u else p.toKey.cached b.instructions = true)
  head : ∀ i, p.arm i → ∃ b xs, u.code.blocks i = some b ∧
    b.instructions = .load (p.out i) p.addr p.offset :: xs
  types : ∀ d, p.replaced d →
    u.code.width p.reg = u.code.width d ∧ u.code.signed p.reg = u.code.signed d

namespace Ready
variable (g : Ready u p) (h : Valid u)
include g

theorem incoming (hit : p.arm i) : dominates u p.pred i := by
  intro path visit
  cases visit with
  | start => simp [g.entry] at hit
  | @step src _ _ _ edge =>
    have := g.origin _ _ edge hit
    simp [this]

theorem original (drop : p.replaced x) : ∃ i, p.arm i ∧ p.out i = x := by
  simp only [replaced,Bool.or_eq_true,beq_iff_eq] at drop
  rcases drop with rfl | rfl
  · exact ⟨p.yes,by simp [arm],by simp [out]⟩
  · exact ⟨p.no,by simp [arm],by simp [out, Ne.symm g.separate]⟩

theorem owned_head (hit : p.arm i) : p.out i ∈ owned u i := by
  obtain ⟨b,xs,hb,hd⟩ := g.head i hit
  rw [at_block hb]
  exact List.mem_append_right _ (by simp [hd,written,info,pureDef])

theorem home (drop : p.replaced x) : ∃ i, p.arm i ∧ x ∈ owned u i := by
  obtain ⟨i,m,rfl⟩ := g.original drop
  exact ⟨_,m,g.owned_head m⟩

omit g in
theorem declared (known : x ∈ owned u i) : x ∈ sites u := by
  rw [(owned_perm u).mem_iff]
  cases hb : u.code.blocks i with
  | none => simp [owned,hb] at known
  | some => exact List.mem_flatMap.mpr ⟨_,u.covers _ _ hb,known⟩

include h in
theorem at_source (hit : x ∈ owned u p.pred) : ¬p.replaced x := by
  intro drop
  obtain ⟨q,arm,member⟩ := g.home drop
  have := h.owner member hit
  simp [this,g.self] at arm

include h in
theorem reg_retained : p.replaced p.reg = false := by
  apply Bool.eq_false_iff.mpr
  intro drop
  obtain ⟨b,hb,src⟩ := g.source
  split at src
  · obtain ⟨_,_,mem⟩ := g.home drop
    exact src (declared mem)
  · apply g.at_source h _ drop
    rw [at_block hb]
    exact List.mem_append_right _ (p.toKey.cached_reg src)

def rename (g : Ready u p) : Subst u.code.width u.code.signed where
  name := p.name
  width := by
    intro x
    unfold name
    split
    · exact (g.types _ ‹_›).1
    · rfl
  sign := by
    intro x
    unfold name
    split
    · exact (g.types _ ‹_›).2
    · rfl

include h in
theorem fixed_param {b : Block u.code.width} (hb : u.code.blocks i = some b)
    (m : x ∈ b.params) : p.replaced x = false := by
  apply Bool.eq_false_iff.mpr
  intro drop
  obtain ⟨q,a,rfl⟩ := g.original drop
  obtain ⟨c,xs,hc,hd⟩ := g.head q a
  have mem : Instruction.load (p.out q) p.addr p.offset ∈ instructions u :=
    FiniteUnit.rows_subset hc (fun _ z => z.instructions) (by simp [hd])
  exact h.parameters hb m mem rfl

#print axioms incoming
#print axioms reg_retained
#print axioms fixed_param
end Ready
end Site
end Optimizer.Sir.Execution.Hoist

namespace Optimizer.Sir.Execution.Hoist.Site
open SSA Dce

variable {w : Nat → Nat}

def rest (p : Site) (i : Nat) (xs : Code w) : Code w := if p.arm i then xs.tail else xs

def extra (p : Site) (i : Nat) : Code w :=
  if p.fresh && i == p.pred then [.load p.reg p.addr p.offset] else []

namespace Ready
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
    (g : Ready u p) (h : Valid u)

def block (i : Nat) (b : Block u.code.width) : Block u.code.width :=
  ⟨b.params, (p.rest i b.instructions).map g.rename.inst ++ p.extra i, g.rename.term b.term⟩

def transform : ExecutionUnit :=
  { u.code with blocks := fun i => (u.code.blocks i).map (g.block i) }

theorem well_formed : validCFG g.transform := by
  apply FiniteUnit.valid_of_blocks
  · obtain ⟨b,hb⟩ := u.entry_block
    exact ⟨g.block u.code.entry b, by simp [transform,hb]⟩
  intro pc b hb e he
  simp only [transform, Option.map_eq_some_iff] at hb
  obtain ⟨orig,ho,rfl⟩ := hb
  change e ∈ successors (g.rename.term orig.term) at he
  rw [Subst.successors_term] at he
  obtain ⟨t,ht,rfl⟩ := List.mem_map.mp he
  obtain ⟨c,hc,fit⟩ := FiniteUnit.target_block ho ht
  refine ⟨g.block t.target c, by simp [Subst.edge, transform, hc], ?_⟩
  change c.params.map u.code.width = (t.args.map g.rename.name).map u.code.width
  simp [fit, List.map_map, Function.comp_def, Subst.width]

def unit : FiniteUnit where
  code := g.transform
  keys := u.keys
  covers := by
    intro j _ hj
    obtain ⟨_,ho,_⟩ := Option.map_eq_some_iff.mp hj
    exact u.covers _ _ ho
  valid := g.well_formed

@[simp] theorem edges_eq : edges g.unit = edges u := by
  funext pc
  simp only [edges,unit,transform]
  cases u.code.blocks pc <;>
    simp [block,Subst.successors_term,List.map_map,Function.comp_def,Subst.edge]

theorem owned_new (hb : u.code.blocks i = some b) :
    owned g.unit i = b.params ++ written (p.rest i b.instructions) ++ written (p.extra (w := u.code.width) i) := by
  have hb' : g.unit.code.blocks i = some (g.block i b) := by simp [unit, transform, hb]
  rw [at_block hb']
  change b.params ++ written ((p.rest i b.instructions).map g.rename.inst ++ p.extra i) = _
  rw [List.append_assoc]
  apply congrArg (b.params ++ ·)
  exact (SSA.written_append _ _).trans
    (congrArg (· ++ written (p.extra (w := u.code.width) i)) (g.rename.written_map _))

include g in
theorem from_arm (hb : u.code.blocks i = some b) (a : p.arm i) :
    ∃ xs, b.instructions = .load (p.out i) p.addr p.offset :: xs := by
  obtain ⟨_,xs,hs,eq⟩ := g.head i a
  rw [hb] at hs
  cases hs
  exact ⟨_,eq⟩

theorem retained (hb : u.code.blocks i = some b) :
    (b.params ++ written (p.rest i b.instructions)).Sublist (owned u i) := by
  rw [at_block hb]
  have prior : (p.rest i b.instructions).Sublist b.instructions := by
    unfold rest
    split
    · exact List.tail_sublist _
    · exact .refl _
  exact (List.Sublist.refl b.params).append (prior.filterMap _)

theorem kept (m : x ∈ owned u i) (safe : p.replaced x = false) : x ∈ owned g.unit i := by
  cases hb : u.code.blocks i with
  | none => simp [owned,hb] at m
  | some b =>
    rw [g.owned_new hb]
    apply List.mem_append_left
    rw [at_block hb] at m
    rcases List.mem_append.mp m with arg | defn
    · exact List.mem_append_left _ arg
    apply List.mem_append_right
    unfold rest
    split
    · rename_i a
      obtain ⟨xs,hx⟩ := g.from_arm hb a
      rw [hx] at defn ⊢
      have ne : x ≠ p.out i := by rintro rfl; simp [p.marked] at safe
      simpa [written,info,pureDef,ne] using defn
    · exact defn

include g in
theorem target_free (fresh : p.fresh) : x ∈ owned u i → x ≠ p.reg := by
  obtain ⟨_,_,src⟩ := g.source
  simp only [fresh, ↓reduceIte] at src
  rintro mem rfl
  exact src (declared mem)

theorem placed : p.reg ∈ owned g.unit p.pred := by
  obtain ⟨b,hb,src⟩ := g.source
  rw [g.owned_new hb]
  split at src
  · next fresh => exact List.mem_append_right _ (by simp [extra,fresh,written,info,pureDef])
  · exact List.mem_append_left _ (List.mem_append_right _ (by
      simpa only [rest,g.self,Bool.false_eq_true,↓reduceIte] using p.toKey.cached_reg src))

include h in
theorem unique : (sites g.unit).Nodup := by
  have inserted {i r : Nat} (m : r ∈ owned g.unit i) :
      r ∈ owned u i ∨ p.fresh ∧ i = p.pred ∧ r = p.reg := by
    cases hb : u.code.blocks i with
    | none => simp [owned,unit,transform,hb] at m
    | some b =>
      rw [g.owned_new hb] at m
      rcases List.mem_append.mp m with old | new
      · exact .inl ((retained hb).subset old)
      · right
        unfold extra at new
        split at new
        · next hit =>
          obtain ⟨fresh,same⟩ := Bool.and_eq_true_iff.mp hit
          exact ⟨fresh,beq_iff_eq.mp same,by simpa [written,info,pureDef] using new⟩
        · simp [written] at new
  apply distinct_sites (u := g.unit) g.keys
  · intro i _
    cases hb : u.code.blocks i with
    | none => simp [owned,unit,transform,hb]
    | some b =>
      rw [g.owned_new hb]
      refine List.nodup_append.mpr ⟨(h.owned i).sublist (retained hb), ?_, ?_⟩
      · unfold extra; split <;> simp [written,info,pureDef]
      · intro x hx y hy eq
        subst y
        unfold extra at hy
        split at hy
        · next hit =>
          exact g.target_free (Bool.and_eq_true_iff.mp hit).1 ((retained hb).subset hx)
            (by simpa [written,info,pureDef] using hy)
        · simp [written] at hy
  · rintro i _ j _ r l m
    rcases inserted l with old | ⟨fresh,left,eq⟩ <;> rcases inserted m with prev | ⟨fr,right,same⟩
    · exact h.owner old prev
    · exact (g.target_free fr old same).elim
    · exact (g.target_free fresh prev eq).elim
    · exact left.trans right.symm

#print axioms well_formed
#print axioms edges_eq
#print axioms placed
#print axioms unique
end Ready
end Optimizer.Sir.Execution.Hoist.Site

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

def start (u : FiniteUnit) (p : Site) (i : Nat) (ps : List Nat) : SSA.Set :=
  fun x => available u i ps x ∨ (p.arm i ∧ p.out i = x)

include g in
theorem tail_scope (hb : u.code.blocks i = some b) :
    after (start u p i b.params) (p.rest i b.instructions) =
      after (available u i b.params) b.instructions := by
  funext x
  unfold start rest
  split
  · next hit =>
    obtain ⟨xs,code⟩ := g.from_arm hb hit
    rw [code,after_cons]
    simp only [List.tail_cons, hit, true_and, after, afterDef, info, pureDef, Option.some.injEq]
  · next missed => simp [missed]

theorem block_home (m : x ∈ written (p.rest i b.instructions)) (hb : u.code.blocks i = some b) :
    x ∈ owned u i :=
  (retained hb).subset (List.mem_append_right _ m)

include g h

theorem not_before (hb : u.code.blocks p.pred = some b)
    (live : after (available u p.pred b.params) b.instructions x) : ¬p.replaced x := by
  rcases live with (arg | earlier) | defn
  · simp [g.fixed_param h hb arg]
  · intro drop
    obtain ⟨q,hit,src⟩ := g.home drop
    obtain ⟨j,_,dom,atJ⟩ := prior_iff.mp earlier
    obtain rfl := h.owner src atJ
    exact h.strict hb ((g.incoming hit).trans dom)
  · exact g.at_source h (by rw [at_block hb]; exact List.mem_append_right _ defn)

theorem not_redefined (hb : u.code.blocks i = some b)
    (m : x ∈ written (p.rest i b.instructions)) : p.replaced x = false := by
  apply Bool.eq_false_iff.mpr
  intro drop
  obtain ⟨q,hit,rfl⟩ := g.original drop
  obtain rfl := h.owner (g.owned_head hit) (block_home m hb)
  obtain ⟨xs,eq⟩ := g.from_arm hb hit
  have nd := (h.scope hb).unique
  rw [eq] at nd
  have ne : p.out q ∉ written xs := by
    exact (List.nodup_cons.mp (show (p.out q :: written xs).Nodup from nd)).1
  exact ne (by simpa [rest,hit,eq] using m)

theorem location (hb : u.code.blocks i = some b)
    (writtenHere : p.reg ∈ written (p.rest i b.instructions)) : i = p.pred := by
  have fromHere := block_home writtenHere hb
  obtain ⟨prior,hp,src⟩ := g.source
  split at src
  · exact (src (declared fromHere)).elim
  · apply h.owner fromHere
    rw [at_block hp]
    exact List.mem_append_right _ (p.toKey.cached_reg src)

theorem stable (hb : u.code.blocks i = some b) :
    g.rename.StableAt (start u p i b.params) (p.rest i b.instructions) := by
  intro d m
  refine ⟨by simp [rename, name, g.not_redefined h hb m], ?_⟩
  intro x ready eq
  change p.name x = d at eq
  unfold name at eq
  split at eq
  · next drop =>
    subst d
    obtain rfl := g.location h hb m
    apply False.elim
    apply g.not_before h hb _ drop
    rw [← g.tail_scope hb]
    exact .inl ready
  · exact eq

theorem input_ok (hb : u.code.blocks i = some b) :
    defined b.term (p.rest i b.instructions) (start u p i b.params) := by
  have uses := h.uses _ _ hb
  unfold rest start
  split
  · next hit =>
    obtain ⟨xs,eq⟩ := g.from_arm hb hit
    rw [eq] at uses ⊢
    simp only [List.tail_cons, hit, true_and]
    exact uses.2.extend (fun x m => m.imp_right Option.some.inj)
  · next missed => exact uses.extend (fun _ m => .inl m)

#print axioms tail_scope
#print axioms not_before
#print axioms not_redefined
#print axioms stable
#print axioms input_ok
end Optimizer.Sir.Execution.Hoist.Site.Ready

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

theorem renamed {w : Nat → Nat} {sg : Nat → Bool} {a b : SSA.Set} {k : Terminator} {xs : Code w}
    (f : Subst w sg) (ok : defined k xs a) (fixed : ∀ d ∈ written xs, f.name d = d)
    (cover : ∀ x, a x → b (f.name x)) : defined (f.term k) (xs.map f.inst) b := by
  induction xs generalizing a b with
  | nil =>
    intro x m
    rw [f.termUses_map] at m
    obtain ⟨y,my,rfl⟩ := List.mem_map.mp m
    exact cover y (ok y my)
  | cons i xs ih =>
    constructor
    · intro x m
      rw [f.uses] at m
      obtain ⟨y,my,rfl⟩ := List.mem_map.mp m
      exact cover y (ok.1 _ my)
    · apply ih ok.2
      · exact fun _ m => fixed _ (((List.Sublist.cons i (.refl xs)).filterMap _).subset m)
      rintro x (old | dst)
      · exact .inl (cover _ old)
      right
      have m : x ∈ written (i :: xs) := List.mem_filterMap.mpr ⟨i,List.mem_cons_self,dst⟩
      rw [f.dst, fixed x m, dst]

include h in
theorem prior_reg (hb : u.code.blocks i = some b) (dom : dominates u p.pred i) :
    prior g.unit i p.reg := by
  refine prior_iff.mpr ⟨p.pred, ?_, ?_, g.placed⟩
  · exact fun eq => h.strict hb (eq ▸ dom)
  · simpa only [dominates,edges_eq] using dom

include h in
theorem scope (hb : u.code.blocks i = some b) (use : start u p i b.params x) :
    available g.unit i b.params (p.name x) := by
  rcases use with (param | before) | ⟨arm,rfl⟩
  · exact .inl (by simpa [name, g.fixed_param h hb param])
  · obtain ⟨j,ne,dom,slot⟩ := prior_iff.mp before
    right
    unfold name
    split
    · next drop =>
      obtain ⟨q,hit,home⟩ := g.home drop
      obtain rfl := h.owner home slot
      exact g.prior_reg h hb ((g.incoming hit).trans dom)
    · next keep =>
      exact prior_iff.mpr ⟨j,ne,by simpa only [dominates,edges_eq] using dom,
        g.kept slot (Bool.eq_false_iff.mpr keep)⟩
  · rw [name, if_pos (p.marked i)]
    exact .inr (g.prior_reg h hb (g.incoming arm))

include h in
theorem valid : Valid g.unit := by
  constructor
  · intro i hi
    rw [edges_eq]
    exact h.reachable i hi
  · exact g.unique h
  · intro i c hc
    obtain ⟨b,hb,rfl⟩ := Option.map_eq_some_iff.mp hc
    change defined (g.rename.term b.term)
      ((p.rest i b.instructions).map g.rename.inst ++ p.extra i) (available g.unit i b.params)
    have changed := renamed g.rename (g.input_ok h hb)
      (fun d m => (g.stable h hb d m).1) (b := available g.unit i b.params) (fun _ => g.scope h hb)
    apply changed.append
    unfold extra
    split
    · exact ⟨fun _ m => by contradiction,fun x m => Or.inl (changed.terminal x m)⟩
    · exact changed.terminal

#print axioms renamed
#print axioms scope
#print axioms valid
end Optimizer.Sir.Execution.Hoist.Site.Ready
