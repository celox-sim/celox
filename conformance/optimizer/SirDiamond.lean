import SirPairing
import SirSSACheck

namespace Optimizer.Sir.Execution.Diamond.Fork
open SSA Dce
variable {u : FiniteUnit} {p : Fork u}

structure Wanted (p : Fork u) where
  list : Bool → List Nat
  valid : ∀ f, Sources p.head.instructions p.cond (p.arm f) f (p.args f) (list f)

def general (p : Fork u) : Wanted p := ⟨p.args,fun _ => .same ..⟩

structure Names (u : FiniteUnit) where
  args : List Nat
  writes : List Nat
  unique : (args ++ writes).Nodup
  free : ∀ r ∈ args ++ writes, r ∉ sites u

structure Bindings (p : Fork u) (names : Names u) where
  choices : List (Choice u.code.width)
  input : Wanted p
  bound : Pairing p.merge p.tail.params (input.list true) (input.list false) names.args choices

namespace Bindings
variable {ns : Names u} (b : Bindings p ns)

theorem source (f : Bool) : srcs f b.choices = b.input.list f := by
  cases f
  · exact b.bound.right
  · exact b.bound.left

theorem mapping (f : Bool) :
    Sources p.head.instructions p.cond (p.arm f) f (p.args f) (srcs f b.choices) := by
  rw [b.source f]
  exact b.input.valid f

theorem yes (h : Valid u) (x) (mx : x ∈ b.choices) : x.yes ∈ sites u := by
  have ok := (p.shapes true).uses p.found (p.hits true) h
  apply p.old true
  apply (b.mapping true).defined ok
  · intro r m
    exact ok.terminal _ (by simpa [termUses,successors,Projected.controlUses] using m)
  · exact List.mem_map_of_mem mx

theorem distinct (h : Valid u) (f : Bool) :
    Distinct p.cond (after p.base (p.arm f)) b.choices := by
  by_cases merge : p.merge
  · constructor
    · intro r m
      exact p.join_fresh h merge (by rw [← b.bound.merged merge]; exact select_sub m) f
    · apply later
      left
      rw [b.bound.merged merge]
      have ok := h.owned p.join
      rw [at_block p.joined] at ok
      exact (List.nodup_append.mp ok).1
  · constructor
    · intro r m old
      rw [b.bound.fresh merge] at m
      exact ns.free r (List.mem_append_left _ m) (p.old f old)
    · apply later
      right
      rw [b.bound.fresh merge]
      exact ⟨(List.nodup_append.mp ns.unique).1, fun _ m hit =>
        ns.free _ (List.mem_append_left _ hit) (b.yes h _ m)⟩

theorem scratch (h : Valid u) (f : Bool) {ds : List (Deposit u.code.width)}
    (names : written (publish p.cond ds) = ns.writes) :
    Scratch p.cond (after p.base (p.arm f)) (outs b.choices) ds := by
  intro d md r m
  have wr : r ∈ ns.writes := by
    rw [← names,emitted_names]
    exact List.mem_flatMap.mpr ⟨_,md,m⟩
  have fresh := ns.free _ (List.mem_append_right _ wr)
  refine ⟨fun old => fresh (p.old f old), ?_⟩
  by_cases merge : p.merge
  · rw [b.bound.merged merge]
    intro arg
    exact fresh (Site.owned_mem (u := u) (i := p.join)
      (by rw [at_block p.joined]; exact List.mem_append_left _ arg))
  intro arg
  obtain ⟨x,mx,rfl⟩ := List.mem_map.mp arg
  rcases x.name p.cond with eq | out
  · rw [eq] at fresh
    exact fresh (b.yes h x mx)
  · have chosen := chosen_mem mx out
    rw [b.bound.fresh merge] at chosen
    exact (List.nodup_append.mp ns.unique).2.2 _ chosen _ wr rfl

#print axioms mapping
#print axioms distinct
#print axioms scratch
end Bindings
end Optimizer.Sir.Execution.Diamond.Fork

namespace Optimizer.Sir.Execution.Diamond
open SSA Schedule
variable {u : FiniteUnit} {four : Bool}

structure Conversion (u : FiniteUnit) (four : Bool) where
  site : Site u four
  exclusive : site.Exclusive
  fresh : site.FreshNames

namespace Fork
variable {p : Fork u} {names : Names u}

def assembleBody (b : Bindings p names) (ds : List (Deposit u.code.width)) :
    Body u.code.width :=
  ⟨p.cond,p.arm true,p.arm false,b.choices,ds⟩

theorem arm_eq (b : Bindings p names) (ds : List (Deposit u.code.width)) (f : Bool) :
    (assembleBody b ds).arm f = p.arm f := by cases f <;> rfl

def conversion (h : Valid u) (m : Plane.Certificate u four) (known : m.mark p.cond)
    (b : Bindings p names) (moves : ∀ f i, i ∈ p.arm f → movable i)
    (ds : List (Deposit u.code.width))
    (stored : buildStores (p.arm true) (p.arm false) names.writes = some ds) :
    Conversion u four :=
  let shape := build_stores stored
  let candidate : Site u four := {
    pc := p.pc, join := p.join, head := p.head, tail := p.tail, plan := assembleBody b ds
    edge := p.edge, inputs := p.args, merge := p.merge, found := p.found
    joined := p.joined, branch := p.branch, marks := m, known := known
    arms := by intro f; rw [arm_eq]; exact p.shapes f
    mapping := by intro f; rw [arm_eq]; exact b.mapping f
    merged := b.bound.merged
    ready := {
      arms := p.pair h moves shape.1
      control := p.control h
      values := by intro f; rw [arm_eq]; exact b.distinct h f
      dest := by intro f; cases f; exact shape.2.2.1; exact shape.2.1
      temps := by intro f; rw [arm_eq]; exact b.scratch h f (shape.2.2.2 _) } }
  { site := candidate
    exclusive := {
      head := p.notHead, entry := p.notEntry, distinct := p.diff, away := p.away
      incoming := by rintro i j ⟨ne,f,rfl⟩ e; exact p.enters f ne e
      joinOnly := fun merge _ hit => p.only merge hit }
    fresh := by
      have eq : candidate.scratch = names.args ++ names.writes := by
        change (if p.merge then [] else written (selectAll p.cond b.choices)) ++
          written (publish p.cond ds) = _
        rw [shape.2.2.2]
        split
        · rename_i merge; rw [b.bound.extra merge]
        · rename_i stay; rw [b.bound.fresh stay]
      unfold Site.FreshNames
      rw [eq]
      exact ⟨names.unique,names.free⟩ }

def eligible (p : Fork u) (m : Plane.Certificate u four) :=
  Projected.ifEligible (if four then some (m.mark p.cond) else none)

theorem marked (m : Plane.Certificate u four) (ok : p.eligible m)
    (abi : four = false → m.mark p.cond) : m.mark p.cond := by
  cases four
  · exact abi rfl
  · simpa [eligible,Projected.if_eligible] using ok

def build (p : Fork u) (h : Valid u) (m : Plane.Certificate u four) (abi : four = false → m.mark p.cond)
    (input : Wanted p) (names : Names u) : Option (Conversion u four) :=
  if gate : p.eligible m then
    if spec : (p.arm true).all movable && (p.arm false).all movable then
      match pairs : choosePairs u.code.width false p.merge p.tail.params
          (input.list true) (input.list false) names.args with
      | none => none
      | some cs =>
        match stored : buildStores (p.arm true) (p.arm false) names.writes with
        | none => none
        | some ds => some (conversion h m (marked m gate abi)
            (p := p) (names := names) ⟨cs,input,pairing pairs⟩ (by
              obtain ⟨y,n⟩ := Bool.and_eq_true_iff.mp spec
              intro f
              cases f
              · exact List.all_eq_true.mp n
              · exact List.all_eq_true.mp y) ds stored)
    else none
  else none

#print axioms conversion
#print axioms marked
#print axioms build
end Fork
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond.Fork
open SSA Fresh
variable {u : FiniteUnit} (p : Fork u)

def differing (w : Nat → Nat) (xs ys : List Nat) :=
  ((xs.zip ys).filter fun (x,y) => x != y).map fun (x,_) => w x

def argWidths (input : Wanted p) :=
  if p.merge then [] else differing u.code.width (input.list true) (input.list false)

def storeWidths := differing u.code.width
  ((WriteRow.rows (p.arm true)).map WriteRow.src) ((WriteRow.rows (p.arm false)).map WriteRow.src)

theorem reserved {limit last : Nat} {used ns ds : List Nat} {w v : Nat → Nat}
    (enough : last < limit ∧ used.length + ns.length ≤ limit)
    (hit : reserve limit used last w ns = some (v,ds)) :
    Slots v (fun r => r ∈ used) ns ds := by
  obtain ⟨_,_,eq,_,slots⟩ := total limit last used ns w enough.1 enough.2
  rw [hit] at eq
  cases eq
  exact slots

/-- The instruction types use a total width function. Compute the new
    register IDs in the Rust order. The constructor of each mux checks
    the reserved width in this representation before using the ID. -/
def allocateNames (input : Wanted p) (extra : List Nat) (limit : Nat) : Option (Names u) :=
  let used := sites u ++ extra
  let last := used.foldl max 0
  let args := p.argWidths input
  let widths := args ++ p.storeWidths
  if enough : last < limit ∧ used.length + widths.length ≤ limit then
    match hit : reserve limit used last u.code.width widths with
    | none => none
    | some (_,ds) =>
      have ok := (reserved enough hit).disjoint
      some {
        args := ds.take args.length, writes := ds.drop args.length
        unique := by rw [List.take_append_drop]; exact ok.1
        free := by
          rw [List.take_append_drop]
          exact fun _ mem old => ok.2 _ mem (List.mem_append_left _ old) }
  else none

theorem allocates (input : Wanted p) (extra : List Nat) (limit : Nat)
    (size : (sites u ++ extra).foldl max 0 < limit)
    (room : (sites u ++ extra).length + (p.argWidths input ++ p.storeWidths).length ≤ limit) :
    (p.allocateNames input extra limit).isSome := by
  obtain ⟨_,_,eq,_⟩ := total limit _ _ _ u.code.width size room
  unfold allocateNames
  simp only [dif_pos (And.intro size room)]
  split
  · rename_i none
    rw [eq] at none
    contradiction
  · rfl

#print axioms reserved
#print axioms allocateNames
#print axioms allocates
end Optimizer.Sir.Execution.Diamond.Fork

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce
variable {u : FiniteUnit} {four : Bool}

/-- A scan can visit any subset in any order. Cost limits and type
    restrictions can only decline more candidates. -/
structure Scan (u : FiniteUnit) (four : Bool) where
  order : List Nat
  counts : Counts u
  marks : Plane.Certificate u four
  inputs : (p : Fork u) → Option (Fork.Wanted p)
  extra : List Nat
  limit : Nat

namespace Scan
variable (sc : Scan u four)

def general (m : Plane.Certificate u four) : Scan u four :=
  ⟨u.keys,Counts.exactCounts u,m,fun p => some p.general,[],2^64⟩

def attempt (h : Valid u) (pc : Nat) : Option (Conversion u four) := do
  let p ← Fork.inspect sc.counts pc
  let inputs ← sc.inputs p
  let ns ← p.allocateNames inputs sc.extra sc.limit
  -- For abstract two-state inputs the same certificate witnesses that
  -- external operations respect the two-state ABI at this use.
  if safe : four = false → sc.marks.mark p.cond then
    p.build h sc.marks safe inputs ns
  else none

def first (h : Valid u) := sc.order.findSome? (sc.attempt h)
end Scan

namespace Conversion
variable (q : Conversion u four)

theorem smaller : q.site.optimize.keys.length < u.keys.length := by
  have one : ∃ i ∈ u.keys, q.exclusive.region.hide i := by
    have diff := q.exclusive.distinct
    obtain ⟨f,ne⟩ : ∃ f, (q.site.edge f).target ≠ q.site.join := by
      by_cases ok : (q.site.edge true).target = q.site.join
      · exact ⟨false,fun eq => diff (ok.trans eq.symm)⟩
      · exact ⟨true,ok⟩
    exact ⟨_,u.covers _ _ (q.site.via f ne),q.site.hide_iff.mpr (.inl ⟨ne,f,rfl⟩)⟩
  obtain ⟨i,key,hidden⟩ := one
  have sub : q.site.optimize.keys.Sublist u.keys := List.filter_sublist
  apply Nat.lt_of_not_le
  intro le
  rw [← sub.eq_of_length_le le] at key
  exact q.exclusive.region.live ((Reachable.retain_iff _ _).mp (List.mem_filter.mp key).2) hidden

theorem preserves (h : Valid u) (keys : u.keys.Nodup) : Valid q.site.optimize :=
  Site.preserves q.exclusive h keys q.fresh

end Conversion

/-- An empty scan, a rejected candidate, or a synthetic callback that
    can observe the whole register file leaves the unit unchanged. -/
def step (sc : Scan u four) (h : Valid u) : FiniteUnit :=
  if (instructions u).any (fun i => (info i).readsAll) then u
  else match sc.first h with
  | none => u
  | some q => q.site.optimize

theorem sound (sc : Scan u four) (h : Valid u) :
    Packed (lower four u.code) (lower four (step sc h).code) := by
  unfold step
  split
  · exact (Related.refl _).packed
  rename_i read
  split
  · exact (Related.refl _).packed
  · rename_i q _
    exact q.site.sound h (by simpa [Copies.Explicit] using read)

theorem preserves (sc : Scan u four) (h : Valid u) (keys : u.keys.Nodup) :
    Valid (step sc h) ∧ (step sc h).keys.Nodup := by
  unfold step
  split
  · exact ⟨h,keys⟩
  split
  · exact ⟨h,keys⟩
  · rename_i q _
    exact ⟨q.preserves h keys,keys.sublist List.filter_sublist⟩

#print axioms Scan.attempt
#print axioms Conversion.smaller
#print axioms sound
#print axioms preserves
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce

/-- Real block maps have distinct keys, even for blocks with no definitions. -/
structure Source where
  unit : FiniteUnit
  valid : Valid unit
  keys : unit.keys.Nodup

abbrev Policy (four : Bool) := (s : Source) → Scan s.unit four

namespace Source
variable {four : Bool} (policy : Policy four)

def advance (s : Source) : Source :=
  let cert := preserves (policy s) s.valid s.keys
  ⟨step (policy s) s.valid, cert.1, cert.2⟩

def size (s : Source) := s.unit.keys.length

theorem progress (s : Source) :
    advance policy s = s ∨ (advance policy s).size < s.size := by
  suffices eq : (advance policy s).unit = s.unit ∨
      (advance policy s).unit.keys.length < s.unit.keys.length by
    rcases eq with same | lt
    · left
      generalize advance policy s = t at *
      cases s; cases t; cases same; rfl
    · exact .inr lt
  simp only [advance,step]
  split
  · exact .inl rfl
  split
  · exact .inl rfl
  · rename_i q _
    exact .inr q.smaller

def repeatSteps : Nat → Source → Source
  | 0, s => s
  | n+1, s =>
    let t := advance policy s
    if t.size < s.size then repeatSteps n t else s

def optimize (s : Source) := repeatSteps policy s.size s

theorem correct (n : Nat) (s : Source) :
    Packed (lower four s.unit.code) (lower four (repeatSteps policy n s).unit.code) ∧
    (s.size ≤ n → advance policy (repeatSteps policy n s) = repeatSteps policy n s) := by
  induction n generalizing s with
  | zero =>
    refine ⟨(Related.refl _).packed, ?_⟩
    intro small
    exact (progress policy s).resolve_right (by omega)
  | succ n ih =>
    rw [repeatSteps]
    split
    · rename_i less
      obtain ⟨rest,done⟩ := ih (advance policy s)
      exact ⟨(sound (policy s) s.valid).trans rest,fun _ => done (by omega)⟩
    · rename_i fixed
      exact ⟨(Related.refl _).packed,fun _ => (progress policy s).resolve_right fixed⟩

theorem fixed (s : Source) : advance policy (optimize policy s) = optimize policy s :=
  (correct policy s.size s).2 (Nat.le_refl _)

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → Source)
    (scan : α → Policy four) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).unit.code)
      (roots.map fun a => (optimize (scan a) (units a)).unit.code) :=
  equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl, fun i {_ _} => congrArg i.drive, fun {_ _} => congrArg view⟩
    fun a => (correct (scan a) (units a).size (units a)).1.aligned

#print axioms progress
#print axioms correct
#print axioms fixed
#print axioms all_inputs
end Source
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond.Examples
open Dce
private def w (_ : Nat) := 1

private def blocks (unknown alias : Bool) : Nat → Option (Block w)
  | 0 => some ⟨[],[.imm 0 ⟨1,if unknown then 1 else 0⟩, .runtimeEvent 1 [0]],
      .branch 0 ⟨1,[]⟩ ⟨2,[]⟩⟩
  | 1 => some ⟨[],[.imm 1 ⟨0,0⟩, .store 0 0 1 1 (by decide)], .jump ⟨3,[1]⟩⟩
  | 2 => some ⟨[],[.load 2 (if alias then 0 else 1) 0, .store 0 0 1 2 (by decide)],
      .jump ⟨3,[2]⟩⟩
  | 3 => some ⟨[3],[.runtimeEvent 2 [3]],.ret⟩
  | _ => none

private def graph (unknown alias : Bool) : FiniteUnit where
  code := ⟨w,fun _ => false,0,blocks unknown alias⟩
  keys := [0,1,2,3]
  covers := by
    intro i b hb
    change blocks unknown alias i = _ at hb
    unfold blocks at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_, _,rfl⟩,?_⟩
    intro i ps t hb e he
    simp only [layout,blocks] at hb
    split at hb <;> simp at hb
    all_goals
      rcases hb with ⟨rfl,rfl⟩
      simp only [successors,List.mem_cons,List.not_mem_nil,or_false] at he
    all_goals first
      | contradiction
      | subst e; exact ⟨_,_,rfl,rfl⟩
      | rcases he with rfl | rfl <;> exact ⟨_,_,rfl,rfl⟩

def input (unknown alias : Bool) : Source where
  unit := graph unknown alias
  valid := SSA.check_iff.mp (by cases unknown <;> cases alias <;> decide +kernel)
  keys := by simp [graph]

def run (unknown alias : Bool) := (Source.optimize (four := true)
  (fun s => Scan.general (Plane.analyze s.unit true)) (input unknown alias)).unit

theorem collapse : (run false false).keys = [0] := by decide +kernel
theorem masked : (run true false).keys = [0,1,2,3] := by decide +kernel
theorem alias : (run false true).keys = [0,1,2,3] := by decide +kernel

theorem destinations : ((run false false).code.blocks 0).map
    (fun b => SSA.written b.instructions) = some [0,1,2,3,4] := by decide +kernel

theorem operands : ((run false false).code.blocks 0).map
    (fun b => b.instructions.map fun i => (info i).uses) =
    some [[],[0],[],[],[0,1,2],[0,1,2],[4],[3]] := by decide +kernel

#print axioms input
#print axioms collapse
#print axioms masked
#print axioms alias
#print axioms destinations
#print axioms operands
end Optimizer.Sir.Execution.Diamond.Examples
