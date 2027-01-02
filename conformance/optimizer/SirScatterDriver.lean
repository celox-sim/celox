import SirScatterSSA

namespace Optimizer.Sir.Execution.Scatter.Driver
open SSA Dce Recognize ControlFlow Materialize Emit Measure
open Projected.Scatter.Driver
variable {u : FiniteUnit} {first i j n : Nat}

abbrev Position := Nat × Nat

/- Use a structural sort so the kernel can reduce repeated scans on
   concrete examples after an edit has changed block enumeration order. -/
def insertPc (i : Nat) : List Nat → List Nat
  | [] => [i]
  | x::xs => if i ≤ x then i::x::xs else x::insertPc i xs

def scanOrder (xs : List Nat) := xs.foldr insertPc []

theorem insert_perm (i : Nat) (xs : List Nat) : (insertPc i xs).Perm (i::xs) := by
  induction xs with
  | nil => exact List.Perm.refl _
  | cons x xs ih =>
    rw [insertPc]
    split
    · exact List.Perm.refl _
    · exact (ih.cons _).trans (List.Perm.swap _ _ _)

theorem insert_order (i : Nat) {xs : List Nat} (ok : xs.Pairwise (· ≤ ·)) :
    (insertPc i xs).Pairwise (· ≤ ·) := by
  induction xs with
  | nil => simp [insertPc]
  | cons x xs ih =>
    have ⟨lb,ys⟩ := List.pairwise_cons.mp ok
    rw [insertPc]
    split
    · next le =>
      exact List.pairwise_cons.mpr ⟨fun z m => Nat.le_trans le
        (by rcases List.mem_cons.mp m with rfl|h; exact Nat.le_refl _; exact lb _ h),ok⟩
    · next gt =>
      refine List.pairwise_cons.mpr ⟨fun y m => ?_,ih ys⟩
      rw [(insert_perm i xs).mem_iff] at m
      rcases List.mem_cons.mp m with rfl|h
      · omega
      · exact lb _ h

theorem scan_order (xs : List Nat) : scanOrder xs = xs.mergeSort := by
  have spec : (scanOrder xs).Perm xs ∧ (scanOrder xs).Pairwise (· ≤ ·) := by
    induction xs with
    | nil => exact ⟨List.Perm.refl _,List.Pairwise.nil⟩
    | cons i xs ih =>
      exact ⟨(insert_perm i (scanOrder xs)).trans (ih.1.cons _),insert_order i ih.2⟩
  apply List.Perm.eq_of_pairwise (le := (· ≤ ·)) _ spec.2
  · simpa using List.pairwise_mergeSort (le:=fun a b : Nat => decide (a ≤ b))
      (by simp; omega) (by simp; omega) xs
  · exact spec.1.trans (List.mergeSort_perm _ _).symm
  · intro a b _ _; exact Nat.le_antisymm

/-- The pass scans all indices, in ascending order of block id. -/
def positions (u : FiniteUnit) : List Position :=
  (scanOrder u.keys).flatMap fun pc =>
    match u.code.blocks pc with
    | none => []
    | some b =>
      ((List.range b.instructions.length).drop firstIndex).map fun j => (pc,j)

theorem positions_iff {pc : Nat} :
    (pc,i) ∈ positions u ↔ ∃ b, u.code.blocks pc = some b ∧ i < b.instructions.length := by
  constructor
  · intro used
    obtain ⟨k,_,mem⟩ := List.mem_flatMap.mp used
    cases hit : u.code.blocks k with
    | none => simp [hit] at mem
    | some b =>
      simp [hit,firstIndex] at mem
      obtain ⟨lt,rfl⟩ := mem
      exact ⟨b,hit,lt⟩
  · rintro ⟨b,hit,lt⟩
    exact List.mem_flatMap.mpr ⟨pc,by simpa [scan_order] using u.covers pc b hit,by simp [hit,firstIndex,lt]⟩

def defines (u : FiniteUnit) (p : Position) :=
  ((u.code.blocks p.1).bind fun b => b.instructions[p.2]?).bind fun row => (info row).dst

def location (u : FiniteUnit) (r : Nat) :=
  (positions u).find? fun p => defines u p == some r

theorem location_ok {r : Nat} {p : Position} (hit : location u r = some p) :
    ∃ b, u.code.blocks p.1 = some b ∧ ∃ op, b.instructions[p.2]? = some op ∧ (info op).dst = some r := by
  unfold location at hit
  have eq := List.find?_some hit
  rw [beq_iff_eq] at eq
  obtain ⟨op,seen,dst⟩ := Option.bind_eq_some_iff.mp eq
  obtain ⟨b,found,index⟩ := Option.bind_eq_some_iff.mp seen
  exact ⟨b,found,op,index,dst⟩

/-- A profitability analysis can remove any candidate or assign it
    any score. Neither choice justifies an unrecognized rewrite. -/
structure Policy where
  shape : Element
  costs : (u : FiniteUnit) → Position → Plan → Option (Nat × Nat)

def search (p : Policy) (l : Typed.Layout u false) : Replace.Search u where
  layout := l
  tables := ⟨p.shape,some l.maskFacts.mark,counts u,location u⟩
  cert := l.maskFacts
  planes := rfl
  limit := 2^64 - 1
  bounded := by decide

theorem search_tables {p : Policy} {l : Typed.Layout u false} {e : Replace.Edit u}
    (hit : Replace.candidateAt (search p l) i j = some e) :
    Counted e ∧ e.pc = i ∧ e.index = j ∧ e.layout = l := by
  unfold Replace.candidateAt at hit
  split at hit <;> try contradiction
  split at hit <;> try contradiction
  split at hit <;> try contradiction
  split at hit <;> try contradiction
  obtain rfl := Option.some.inj hit
  exact ⟨rfl,rfl,rfl,rfl⟩

def names (e : Replace.Edit u) := (sites u ++ operandsOf u) ++ Materialize.arguments e.plan
def nextName (e : Replace.Edit u) := (names e).max?.getD 0 + 1

theorem fresh {e : Replace.Edit u} (m : i ∈ names e) : i < nextName e := by
  unfold nextName
  cases eq : (names e).max? with
  | none => exact False.elim (List.ne_nil_of_mem m (List.max?_eq_none_iff.mp eq))
  | some r => exact Nat.lt_succ_of_le ((List.max?_eq_some_iff.mp eq).2 _ m)

def roomFor (e : Replace.Edit u) :=
  !conditional e.plan u.code.width ||
    (List.range (e.plan.partition.peeled.length+1)).all fun i =>
      u.code.width (nextName e+i) == 1

def allocate (e : Replace.Edit u) (ok : roomFor e) : Build u where
  e := e
  first := nextName e
  fresh := fun _ m => fresh (List.mem_append_left _ m)
  temps := by
    refine ⟨fun _ m => fresh (List.mem_append_right _ m),?_⟩
    intro branch i le
    simp [roomFor,branch] at ok
    exact ok _ (Nat.lt_succ_of_le le)
#print axioms insert_perm
#print axioms insert_order
#print axioms scan_order
#print axioms positions_iff
#print axioms location_ok
#print axioms search_tables
#print axioms fresh
end Optimizer.Sir.Execution.Scatter.Driver

namespace Optimizer.Sir.Execution.Scatter.Driver
open SSA Dce Recognize ControlFlow Materialize Emit Measure
open Projected.Scatter.Driver
variable {u : FiniteUnit} {first i j n : Nat}

structure Offer (u : FiniteUnit) where
  build : Build u
  counted : Counted build.e
  gain : Nat

def locate (x : Offer u) : Position := (x.build.e.pc,x.build.e.index)

def propose (p : Policy) (l : Typed.Layout u false) (ij : Position) : Option (Offer u) :=
  match hit : Replace.candidateAt (search p l) ij.1 ij.2 with
  | none => none
  | some e =>
    if space : roomFor e then
      match p.costs u ij e.plan with
      | none => none
      | some (removed,introduced) =>
        if Projected.Scatter.Plan.unprofitable removed introduced then none
        else some ⟨allocate e space,(search_tables hit).1,removed-introduced⟩
    else none

def offers (p : Policy) (l : Typed.Layout u false) := (positions u).filterMap (propose p l)

theorem offer_site {p : Policy} {l : Typed.Layout u false} {ij : Position} {o : Offer u}
    (hit : propose p l ij = some o) :
    locate o = ij ∧ 0 < o.gain ∧ o.build.e.layout = l := by
  unfold propose at hit
  split at hit <;> try contradiction
  next e found =>
    split at hit <;> try contradiction
    split at hit <;> try contradiction
    split at hit <;> try contradiction
    next less =>
      obtain rfl := Option.some.inj hit
      obtain ⟨_,pc,index,layout⟩ := search_tables found
      refine ⟨Prod.ext pc index,?_,layout⟩
      simp [Projected.Scatter.Plan.unprofitable] at less
      exact Nat.sub_pos_of_lt less

def prefer (x y : Offer u) :=
  better x.gain y.gain || (tie x.gain y.gain && earlier (locate x) (locate y))

def pick (best : Option (Offer u)) (x : Offer u) :=
  let replace := (best.map (prefer x)).getD noBest
  if takePlan replace then some x else best

def ranks (x y : Offer u) :=
  y.gain < x.gain ∨ (y.gain = x.gain ∧
    ((locate x).1 < (locate y).1 ∨
     ((locate x).1 = (locate y).1 ∧ (locate x).2 ≤ (locate y).2)))

theorem ranks_refl (x : Offer u) : ranks x x := by simp [ranks]

theorem ranks_trans {x y z : Offer u} (a : ranks x y) (b : ranks y z) : ranks x z := by
  unfold ranks at *
  omega

theorem order (x y : Offer u) :
    pick (some y) x = some x ∧ ranks x y ∨ pick (some y) x = some y ∧ ranks y x := by
  simp only [pick,Option.map_some,Option.getD_some,takePlan]
  split
  · rename_i h
    left
    refine ⟨rfl,?_⟩
    simp [prefer,better,tie,earlier] at h
    unfold ranks; omega
  · rename_i h
    right
    refine ⟨rfl,?_⟩
    simp [prefer,better,tie,earlier] at h
    unfold ranks; omega
#print axioms offer_site
#print axioms ranks_refl
#print axioms ranks_trans
#print axioms order
end Optimizer.Sir.Execution.Scatter.Driver

namespace Optimizer.Sir.Execution.Scatter.Driver
open SSA Dce Recognize ControlFlow Materialize Emit Measure
open Projected.Scatter.Driver
variable {u : FiniteUnit} {first i j n : Nat}

def Top (xs : List (Offer u)) (choice : Option (Offer u)) : Prop :=
  match choice with
  | none => xs = []
  | some o => o ∈ xs ∧ ∀ x ∈ xs, ranks o x

theorem advance {xs : List (Offer u)} {best : Option (Offer u)}
    (ok : Top xs best) (x : Offer u) : Top (xs ++ [x]) (pick best x) := by
  cases best with
  | none =>
    change xs = [] at ok
    subst xs
    simp [pick,noBest,takePlan,Top,ranks_refl]
  | some y =>
    obtain ⟨seen,maximal⟩ := ok
    rcases order x y with ⟨eq,h⟩ | ⟨eq,h⟩
    · rw [eq]
      refine ⟨by simp,fun z mem => ?_⟩
      rcases List.mem_append.mp mem with old|last
      · exact ranks_trans h (maximal _ old)
      · obtain rfl := List.mem_singleton.mp last
        exact ranks_refl _
    · rw [eq]
      refine ⟨List.mem_append_left _ seen,fun z mem => ?_⟩
      rcases List.mem_append.mp mem with old|last
      · exact maximal _ old
      · obtain rfl := List.mem_singleton.mp last
        exact h

theorem select (xs : List (Offer u)) {prior : List (Offer u)} {best : Option (Offer u)}
    (ok : Top prior best) : Top (prior ++ xs) (xs.foldl pick best) := by
  induction xs generalizing prior best with
  | nil => simpa
  | cons x xs ih => simpa using ih (advance ok x)

def findBest (p : Policy) (l : Typed.Layout u false) := (offers p l).foldl pick none

theorem best (p : Policy) (l : Typed.Layout u false) : Top (offers p l) (findBest p l) := by
  simpa using select (offers p l) (prior:=[]) (best:=none) rfl

theorem exhausted {p : Policy} {l : Typed.Layout u false} :
    findBest p l = none ↔ ∀ ij ∈ positions u, propose p l ij = none := by
  have ok := best p l
  constructor
  · intro h ij m
    rw [h] at ok
    change offers p l = [] at ok
    cases hit : propose p l ij with
    | none => rfl
    | some x =>
      have : x ∈ offers p l := List.mem_filterMap.mpr ⟨ij,m,hit⟩
      simp [ok] at this
  · intro h
    cases hit : findBest p l with
    | none => rfl
    | some x =>
      rw [hit] at ok
      obtain ⟨m,_⟩ := ok
      obtain ⟨ij,mem,found⟩ := List.mem_filterMap.mp m
      rw [h ij mem] at found
      contradiction

theorem selected {p : Policy} {l : Typed.Layout u false} {x : Offer u}
    (hit : findBest p l = some x) :
    propose p l (locate x) = some x ∧ 0 < x.gain ∧ x.build.e.layout = l ∧
    ∀ y ∈ offers p l, ranks x y := by
  have ok := best p l
  rw [hit] at ok
  obtain ⟨mem,maximal⟩ := ok
  obtain ⟨ij,_,found⟩ := List.mem_filterMap.mp mem
  obtain ⟨rfl,pos,lay⟩ := offer_site found
  exact ⟨found,pos,lay,maximal⟩
#print axioms advance
#print axioms select
#print axioms best
#print axioms exhausted
#print axioms selected
end Optimizer.Sir.Execution.Scatter.Driver

namespace Optimizer.Sir.Execution.Scatter.Driver
open SSA Dce Recognize ControlFlow Materialize Emit Measure
open Projected.Scatter.Driver
variable {u : FiniteUnit} {first i j n : Nat}

open Typed Projected.Scatter.Apply

/- Keep the typed expressions in the old prefix and continuation so
   that the next iteration really can find another packed store. -/
def rest (z : Build u) :=
  (z.e.layout.lines z.e.pc).drop (endOf z.e.index z.e.plan.stores.targets.length)

def newLines (z : Build u) (label : Label) :=
  if label = .suffix then rest z else (z.inserted label).instructions.map Line.other

def headLines (z : Build u) :=
  let before := (z.e.layout.lines z.e.pc).take z.e.index ++
    (headOps u.code.width z.e.plan z.first).map Line.other
  if z.branch then before else before ++ rest z

theorem read_rest (z : Build u) :
    (rest z).map (Line.inst z.e.layout.config) = z.e.post := by
  rw [rest,List.map_drop,z.e.layout.source _ _ z.e.found]
  rfl

theorem read_head (z : Build u) :
    (headLines z).map (Line.inst z.e.layout.config) = z.head.instructions := by
  cases choice : z.branch <;>
    simp [headLines,choice,Build.head,List.map_take,
      show (z.e.layout.lines z.e.pc).map (Line.inst z.e.layout.config) =
        z.e.original.instructions from z.e.layout.source _ _ z.e.found,
      Replace.Edit.pre,Function.comp_def,read_rest]

theorem read_new (z : Build u) (label : Label) :
    (newLines z label).map (Line.inst z.e.layout.config) = (z.inserted label).instructions := by
  unfold newLines
  split
  · next eq => subst label; exact read_rest _
  · simp [Function.comp_def]

def adjust (z : Build u) : Typed.Layout z.unit false where
  bit := z.e.layout.bit
  lines := fun pc =>
    if pc ∈ z.extra then newLines (u:=u) z (decode z.e.top pc)
    else if pc = z.e.pc then headLines (u:=u) z else z.e.layout.lines pc
  source := by
    intro pc b hit
    change z.code.blocks pc = some b at hit
    change List.map (Line.inst z.e.layout.config) _ = _
    by_cases m : pc ∈ z.extra
    · simp only [Build.code,if_pos m] at hit
      obtain rfl := Option.some.inj hit
      rw [if_pos m]
      exact read_new _ _
    · simp only [Build.code,if_neg m] at hit
      obtain ⟨a,ha,rfl⟩ := Option.map_eq_some_iff.mp hit
      rw [if_neg m,Build.old]
      split
      · exact read_head _
      · exact z.e.layout.source _ _ ha

def cleanup (l : Typed.Layout u false) : Typed.Layout (Prune.optimize u) false where
  bit := l.bit
  lines := fun pc => (l.lines pc).filter fun row =>
    Projected.Scatter.Prune.retain (Prune.remove u (Line.inst l.config row))
  source := by
    intro pc b hit
    obtain ⟨a,ha,rfl⟩ := Option.map_eq_some_iff.mp hit
    change List.map (Line.inst l.config) _ = (Prune.block u a).instructions
    unfold Prune.block
    simp only
    rw [← l.source _ _ ha,List.filter_map]
    rfl
#print axioms read_rest
#print axioms read_head
#print axioms read_new
end Optimizer.Sir.Execution.Scatter.Driver

namespace Optimizer.Sir.Execution.Scatter.Driver
open SSA Dce Recognize ControlFlow Materialize Emit Measure
open Projected.Scatter.Driver
variable {u : FiniteUnit} {first i j n : Nat}

structure State where
  unit : FiniteUnit
  layout : Typed.Layout unit false
  dirty : Bool

def Ready (s : State) := Valid s.unit ∧ Copies.Explicit s.unit ∧ s.unit.keys.Nodup

def stopped (p : Policy) (s : State) :=
  s.dirty = false ∧ ∀ ij ∈ positions s.unit, propose p s.layout ij = none

def next (p : Policy) (s : State) : Option State :=
  match findBest p s.layout with
  | some x => some ⟨x.build.unit,adjust x.build,afterStore⟩
  | none => if shouldSweep s.dirty then some ⟨Prune.optimize s.unit,cleanup s.layout,afterSweep⟩
            else none

theorem normal {p : Policy} {s : State} : next p s = none ↔ stopped p s := by
  unfold stopped
  rw [← exhausted]
  cases h : findBest p s.layout <;> simp [next,h,shouldSweep]

def weight (xs : List Nat) (s : State) := 2 * xs.length + if s.dirty then 2 else 1

theorem progress {p : Policy} {s t : State} {xs : List Nat} (ok : Ready s)
    (source : Supply s.unit xs) (go : next p s = some t) :
    Ready t ∧ Packed (lower false t.unit.code) (lower false s.unit.code) ∧
    ∃ ys, Supply t.unit ys ∧ weight ys t < weight xs s := by
  obtain ⟨valid,read,keys⟩ := ok
  unfold next at go
  split at go
  · next x _ =>
      obtain rfl := Option.some.inj go
      refine ⟨⟨x.build.valid_result valid keys,x.build.explicit read,x.build.keys_valid keys⟩,
        x.build.preserves_execution valid read,reserve x.build.e xs,
        after_edit (z:=x.build) x.counted source,?_⟩
      have drops := shrinks source x.build.e
      simp only [weight,afterStore,↓reduceIte]
      split <;> omega
  · split at go
    · next dirty =>
      obtain rfl := Option.some.inj go
      refine ⟨⟨Prune.preserves valid read,Prune.explicit read,keys⟩,
        Prune.backwards_pack valid read false,xs,after_prune source,?_⟩
      change s.dirty = true at dirty
      simp [weight,dirty,afterSweep]
    · contradiction

/-- Exhausting the counter is distinct from the exit of the Rust loop. -/
def rounds (p : Policy) : Nat → State → Option State
  | 0,_ => none
  | n+1,s =>
    match next p s with
    | none => some s
    | some t => rounds p n t

theorem finishes (p : Policy) (s : State) (ok : Ready s) {xs : List Nat}
    (source : Supply s.unit xs) (room : weight xs s ≤ n) :
    ∃ t, rounds p n s = some t ∧ Ready t ∧ stopped p t ∧
      Packed (lower false t.unit.code) (lower false s.unit.code) := by
  induction n generalizing s xs with
  | zero => unfold weight at room; split at room <;> omega
  | succ n ih =>
    rw [rounds]
    cases go : next p s with
    | none => exact ⟨s,rfl,ok,normal.mp go,(Related.refl _).packed⟩
    | some t =>
      obtain ⟨valid,sem,ys,left,lt⟩ := progress ok source go
      obtain ⟨v,endAt,safe,fixed,sound⟩ := ih t valid left (by omega)
      exact ⟨v,endAt,safe,fixed,sound.trans sem⟩
#print axioms normal
#print axioms progress
#print axioms finishes
end Optimizer.Sir.Execution.Scatter.Driver

namespace Optimizer.Sir.Execution.Scatter.Driver
open SSA Dce Recognize ControlFlow Materialize Emit Measure
open Projected.Scatter.Driver
variable {u : FiniteUnit} {first i j n : Nat}

theorem stable {p : Policy} {s t : State} (done : rounds p n s = some t) (k : Nat) :
    rounds p (n+k) s = some t := by
  induction n generalizing s with
  | zero => contradiction
  | succ n ih =>
    rw [Nat.succ_add,rounds]
    rw [rounds] at done
    cases h : next p s <;> rw [h] at done
    · exact done
    · exact ih done

def bound (s : State) := weight (census s.unit) s

def finish (p : Policy) (s : State) := (rounds p (bound s) s).getD s

/-- Every valid input reaches the clean exit. Any larger bound gives the
    same answer. In particular no failure-to-finish fallback is taken. -/
theorem fixed (p : Policy) (s : State) (h : Ready s) :
    (∀ k, rounds p (bound s + k) s = some (finish p s)) ∧
    Ready (finish p s) ∧ stopped p (finish p s) ∧
    Packed (lower false (finish p s).unit.code) (lower false s.unit.code) := by
  obtain ⟨t,done,ok,fixedPoint,equiv⟩ :=
    finishes p s h (xs:=census s.unit) (fun _ m _ => m) (n:=bound s) (Nat.le_refl _)
  have eq : finish p s = t := by simp [finish,done]
  rw [eq]
  exact ⟨stable done,ok,fixedPoint,equiv⟩

def start (l : Typed.Layout u false) : State := ⟨u,l,Projected.Scatter.Driver.initial⟩

def run (p : Policy) (four : Bool) (u : FiniteUnit) (l : Typed.Layout u four) : FiniteUnit :=
  if rejectMode four || rejectUnit (SSA.check u) then u
  else match four with
  | true => u
  | false => (finish p (start l)).unit

theorem bypass (p : Policy) (four : Bool) (l : Typed.Layout u four)
    (h : four ∨ ¬ Valid u) : run p four u l = u := by
  unfold run
  rw [if_pos]
  rw [← SSA.check_iff] at h
  simpa [rejectMode,rejectUnit] using h

theorem sound (p : Policy) (four : Bool) (l : Typed.Layout u four)
    (read : Copies.Explicit u) (keys : u.keys.Nodup) :
    Packed (lower four (run p four u l).code) (lower four u.code) := by
  cases four with
  | true =>
    rw [bypass _ _ _ (Or.inl rfl)]
    exact (Related.refl _).packed
  | false =>
    unfold run
    split
    · exact (Related.refl _).packed
    · next valid =>
      have h : Valid u := by simpa [rejectMode,rejectUnit,SSA.check_iff] using valid
      exact (fixed p (start l) ⟨h,read,keys⟩).2.2.2

/-- Repeated discovery, allocation, CFG edits and dead code removal over
    every unit. Includes failures, triggers and all observations. -/
theorem all_inputs {α : Type} (roots : Roots α) (units : α → FiniteUnit)
    (p : α → Policy) (four : Bool) (l : ∀ k, Typed.Layout (units k) four)
    (read : ∀ k, Copies.Explicit (units k)) (keys : ∀ k, (units k).keys.Nodup)
    (view : Memory → View) :
    Equivalent four view (roots.map fun k => (units k).code)
      (roots.map fun k => (run (p k) four (units k) (l k)).code) := by
  intro m requests
  symm
  exact equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    (fun a => (sound (p a) four (l a) (read a) (keys a)).aligned) m requests
#print axioms stable
#print axioms fixed
#print axioms bypass
#print axioms sound
#print axioms all_inputs
end Optimizer.Sir.Execution.Scatter.Driver
