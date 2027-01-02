import SirSparseSites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


def Good (l : Rewrite.Layout) (p : Range) (xs : List (Instruction w)) :=
  ∀ ins ∈ xs, Discipline.checked l p ins

def Valid (l : Rewrite.Layout) (p : Range) (g : Pair) (decode : Decode) :=
  ∀ (phase : Bool) pc (b : Block (g.unit phase).code.width),
    (g.unit phase).code.blocks pc = some b → Good l p (decode b.instructions)

/-- A local relation for changing a block underneath the proof for
    another object. Both the legality of each operand and the entire
    transfer from every possible incoming flag matter at a join. -/
structure Related (l : Rewrite.Layout) (p : Range) (xs ys : List (Instruction w)) : Prop where
  valid : Good l p xs → Good l p ys
  same : ∀ j x,
    walk j (actions p ys) x = walk j (actions p xs) x ∧
    RoundTrip.ready j (actions p ys) x = RoundTrip.ready j (actions p xs) x

variable {xs ys zs : List (Instruction w)}

theorem Related.refl (l : Rewrite.Layout) (p : Range) (xs : List (Instruction w)) :
    Related l p xs xs := ⟨id,fun _ _ => ⟨rfl,rfl⟩⟩

theorem Related.trans (a : Related l p xs ys) (b : Related l p ys zs) : Related l p xs zs :=
  ⟨fun h => b.valid (a.valid h),fun j x => ⟨(b.same j x).1.trans (a.same j x).1,
    (b.same j x).2.trans (a.same j x).2⟩⟩

theorem edit_others (r : Locations l p) (free : d (l.object p.src) = false)
    (xs : List (Instruction w)) : Related l p xs (Batch.changeCode l d xs) :=
  ⟨fun ok _ mem => Batch.local_check r.same free ok mem,Batch.evolution r.same free xs⟩

def disjoint (l : Rewrite.Layout) (p q : Range) :=
  l.object q.src ≠ l.object p.src

theorem remote (r : Locations l p) {q : Range} (other : Locations l q) (free : disjoint l p q)
    (off n : Nat) :
    Discipline.checked l p (Instruction.commit (width := w) q.src q.dst off n []) ∧
      Action.decode p (Instruction.commit (width := w) q.src q.dst off n []) =
        .other (.commit q.src q.dst off n []) := by
  have left := Batch.separate_object r.same (a := q.src) free
  have right := Batch.separate_object r.same (a := q.dst) (by rw [other.same]; exact free)
  exact ⟨Discipline.copy left right,by simp [Action.decode,left.src,left.dst]⟩

#print axioms Related.refl
#print axioms Related.trans
#print axioms edit_others
#print axioms remote
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable {q : Range}

/-- A different object's logical marker remains Other after expansion.
    The native bit count need not equal the source marker width. -/
theorem expand_one (r : Locations l p) (other : Locations l q) (free : disjoint l p q)
    (ins : Instruction w) :
    (Discipline.checked l p ins → Discipline.checked l p (marker q ins)) ∧
    (Action.decode p (marker q ins)).op = (Action.decode p ins).op := by
  have unchanged (h : marker q ins = ins) :
      (Discipline.checked l p ins → Discipline.checked l p (marker q ins)) ∧
      (Action.decode p (marker q ins)).op = (Action.decode p ins).op := by
    rw [h]; exact ⟨id,rfl⟩
  cases ins with
  | commit a b off n tr =>
    cases off <;> cases tr <;> try exact unchanged rfl
    by_cases hit : a = q.src ∧ b = q.dst
    · rw [marker,if_pos hit,hit.1,hit.2]
      have before := remote (w := w) r other free 0 n
      have after := remote (w := w) r other free q.off q.bits
      exact ⟨fun _ => after.1,by rw [before.2,after.2]; rfl⟩
    · exact unchanged (by rw [marker,if_neg hit])
  | _ => exact unchanged rfl

theorem expand_other (r : Locations l p) (other : Locations l q) (free : disjoint l p q)
    (xs : List (Instruction w)) : Related l p xs (decode q xs) := by
  have same : actions p (decode q xs) = actions p xs := by
    simp [actions,decode,ops,script,List.map_map,Function.comp_def,
      fun ins => (expand_one r other free ins).2]
  refine ⟨?_,fun _ _ => by rw [same]; exact ⟨rfl,rfl⟩⟩
  intro ok y h
  obtain ⟨ins,m,rfl⟩ := List.mem_map.mp h
  exact (expand_one r other free ins).1 (ok _ m)

theorem commute (a : Range) (b : Range) (different : a.src ≠ b.src) (ins : Instruction w) :
    marker a (marker b ins) = marker b (marker a ins) := by
  cases ins with
  | commit s t k n tr =>
    cases k <;> cases tr <;> try rfl
    by_cases left : s = a.src ∧ t = a.dst
    · have right : ¬(s = b.src ∧ t = b.dst) := fun h => different (left.1.symm.trans h.1)
      simp only [marker,if_neg right,if_pos left]
      cases a.off <;> simp [right]
    · by_cases right : s = b.src ∧ t = b.dst
      · simp only [marker,if_neg left,if_pos right]
        cases b.off <;> simp [left]
      · simp [marker,left,right]
  | _ => rfl

#print axioms expand_one
#print axioms expand_other
#print axioms commute
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


def expand (ps : List Range) (xs : List (Instruction w)) :=
  ps.foldl (fun ys p => decode p ys) xs

def layout (l : Rewrite.Layout) (ps : List Range) := ∀ q ∈ ps, Locations l q

theorem skip (r : Locations l p) (valid : layout l ps)
    (miss : l.object p.src ∉ Batch.objects l ps) (xs : List (Instruction w)) :
    Related l p xs (expand ps xs) := by
  induction ps generalizing xs with
  | nil => exact Related.refl ..
  | cons q qs ih =>
    simp only [Batch.objects,List.map_cons,List.mem_cons,not_or] at miss
    have free : disjoint l p q := Ne.symm miss.1
    exact (expand_other r (valid q List.mem_cons_self) free xs).trans
      (ih (fun a m => valid a (List.mem_cons_of_mem _ m)) miss.2 (decode q xs))

theorem unique (r : Locations l p) (valid : layout l ps) (present : p ∈ ps)
    (distinct : (Batch.objects l ps).Nodup) (xs : List (Instruction w)) :
    Related l p (decode p xs) (expand ps xs) := by
  induction ps generalizing xs with
  | nil => contradiction
  | cons q qs ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp distinct
    have others : layout l qs := fun a m => valid a (List.mem_cons_of_mem _ m)
    rcases List.mem_cons.mp present with rfl|inTail
    · exact skip r others fresh (decode _ xs)
    · have free : disjoint l p q :=
        fun h => fresh (List.mem_map.mpr ⟨p,inTail,h.symm⟩)
      have first := expand_other r (valid q List.mem_cons_self) free (decode p xs)
      have diff : q.src ≠ p.src := fun h => free (congrArg l.object h)
      have eq : decode q (decode p xs) = decode p (decode q xs) := by
        simp [decode,List.map_map,Function.comp_def,commute q p diff]
      rw [eq] at first
      exact first.trans (ih others inTail tail (decode q xs))

#print axioms skip
#print axioms unique
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


/-- Change only the instruction lists. Keep register layouts, labels,
    block parameters, terminators and both copies of the entry label. -/
def revised (f : Decode) (u : FiniteUnit) := Visibility.apply u (fun _ => f)

def graph (f : Decode) (g : Pair) : Pair :=
  ⟨g.layout,revised f g.evaluation,revised f g.application⟩

variable (f : Decode) (g : Pair)

theorem side (phase : Bool) :
    (graph f g).unit phase = revised f (g.unit phase) := by cases phase <;> rfl

theorem allocated (u : FiniteUnit) :
    EventGraph.allocated (revised f u) = EventGraph.allocated u := by
  simp only [EventGraph.allocated,revised,Visibility.apply,Visibility.rewrite,Option.isSome_map]

theorem name (phase : Bool) (pc : Nat) :
    (graph f g).id phase pc = g.id phase pc := by
  cases phase with
  | false => rfl
  | true =>
    simp only [Pair.id,Pair.before,EventGraph.offset,EventGraph.space,EventGraph.unit,graph,allocated]

theorem edge (layout : EventGraph.Layout) (u : FiniteUnit) (pc : Nat) :
    (EventGraph.unit layout (revised f u)).next pc = (EventGraph.unit layout u).next pc := by
  simp only [EventGraph.unit,revised,Visibility.apply,Visibility.rewrite]
  cases u.code.blocks pc <;> rfl

theorem successors (phase : Bool) (pc : Nat) :
    (graph f g).next phase pc = g.next phase pc := by
  rw [Pair.next,Pair.next,name]
  simp only [Pair.graph,EventGraph.splice,graph,edge]
  simp only [EventGraph.space,EventGraph.unit,allocated]
  rfl

theorem extract (phase : Bool) (test : {w : Nat → Nat} → List (Instruction w) → Prop)
    (here : ∀ b : Block (g.unit phase).code.width, (g.unit phase).code.blocks pc = some b →
      test (f b.instructions))
    {b : Block ((graph f g).unit phase).code.width}
    (hit : ((graph f g).unit phase).code.blocks pc = some b) : test b.instructions := by
  cases phase with
  | false =>
    obtain ⟨old,m,rfl⟩ := Option.map_eq_some_iff.mp
      (show (g.evaluation.code.blocks pc).map (decoded f) = some b from hit)
    exact here old m
  | true =>
    obtain ⟨old,m,rfl⟩ := Option.map_eq_some_iff.mp
      (show (g.application.code.blocks pc).map (decoded f) = some b from hit)
    exact here old m

#print axioms side
#print axioms allocated
#print axioms name
#print axioms edge
#print axioms successors
#print axioms extract
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable (flow : Flow g p) (f : Decode)
variable (ok : Valid l p g flow.decode)
variable (edit : ∀ {w} (xs : List (Instruction w)), Related l p (flow.decode xs) (f xs))

def finalFlags (p : Range) (start : Facts) (xs : List (Instruction w)) : Facts :=
  fun i => walk i (actions p xs) (start i)

structure BlockFacts (g : Pair) (p : Range) (seen : Nat → Facts → Prop)
    (phase : Bool) (pc : Nat) (start : Facts) (xs : List (Instruction w)) : Prop where
  legal : (script p xs).all Action.legal
  ready : ∀ i, p.inside i → RoundTrip.ready i (actions p xs) (start i)
  done : g.next phase pc = [] → ∀ i, p.inside i → finalFlags p start xs i ≠ .pending
  follow : ∀ dst ∈ g.next phase pc, seen dst (finalFlags p start xs)

include ok edit

theorem transport {phase : Bool} {start : Facts}
    {b : Block ((graph f g).unit phase).code.width}
    (hit : ((graph f g).unit phase).code.blocks pc = some b)
    (seen : flow.seen ((graph f g).id phase pc) start) :
    BlockFacts (graph f g) p flow.seen phase pc start b.instructions := by
  rw [name] at seen
  refine extract f g phase (BlockFacts (graph f g) p flow.seen phase pc start) ?_ hit
  intro old atPc
  have same := edit old.instructions
  have safe := flow.safe atPc seen
  have eq : finalFlags p start (f old.instructions) =
      afterBlock p start (decoded flow.decode old) :=
    funext fun i => (same.same i (start i)).1
  constructor
  · apply List.all_eq_true.mpr
    intro a m
    obtain ⟨i,mem,rfl⟩ := List.mem_map.mp m
    exact (same.valid (ok phase pc old atPc) i mem).1
  · intro i hi
    rw [(same.same i _).2]
    exact safe.ready i hi
  · rw [eq,successors]
    exact safe.done
  · rw [eq,successors]
    exact fun _ edge => flow.follow atPc seen edge

theorem compatible (phase : Bool) :
    Dense.compatible l p ((graph f g).unit phase) := by
  apply List.all_eq_true.mpr
  intro a m
  obtain ⟨ins,mem,rfl⟩ := List.mem_map.mp m
  obtain ⟨pc,b,hb,h⟩ := Access.occurrence _ mem
  have here := extract f g phase (Good l p)
    (fun old hit => (edit old.instructions).valid (ok phase pc old hit)) hb
  exact (here ins h).2

#print axioms transport
#print axioms compatible
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable (flow : Flow g p) (f : Decode)
variable (ok : Valid l p g flow.decode)
variable (edit : ∀ {w} (xs : List (Instruction w)), Related l p (flow.decode xs) (f xs))

def lifted : Flow (graph f g) p where
  decode := fun xs => xs
  erase _ := rfl
  entry := flow.entry
  seen := flow.seen
  start := flow.start
  safe hit seen :=
    let safe := transport flow f ok edit hit seen
    ⟨safe.legal,safe.ready,safe.done⟩
  follow hit seen := fun {_} edge => (transport flow f ok edit hit seen).follow _ edge

theorem same_cut :
    cut (graph f g) p flow.seen = cut g p flow.seen := by
  unfold cut
  rw [name]
  rfl

include ok edit

theorem result (loc : Locations l p) (phase : Bool) :
    Sequence.Piece (Dense.visible p) (incoming g p flow phase) (outgoing g p flow phase)
      (lower four (revised f (g.unit phase)).code)
      (lower four (Rewrite.unit l (Dense.select l p) (revised f (g.unit phase))).code) := by
  have eq := unmodified (graph f g) four phase
  have h := Dense.step (four := four) (graph f g) p (lifted flow f ok edit) phase
  change Dense.source (graph f g) (lifted flow f ok edit).decode four phase = _ at eq
  rw [eq,Dense.target,← rewrite_eq l p loc _ (compatible flow f ok edit phase),side] at h
  simp only [incoming,outgoing,lifted,same_cut] at h
  exact h

#print axioms same_cut
#print axioms result
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


theorem dense_valid (ok : Checks.Accepted l g p) :
    Valid l p g (dense g p (Checks.accepted ok)).decode := by
  intro phase pc b hit ins mem
  exact Batch.rules.mp (ok.instructions phase) _ (Access.contains hit mem)

theorem sparse_valid (ok : Accepted l g p) :
    Valid l p g (flow ok).decode := by
  intro phase pc b hit ins mem
  obtain ⟨a,m,rfl⟩ := List.mem_map.mp mem
  have rule := local_actions ok hit _ (List.mem_map_of_mem (f := Action.decode p) m)
  simp only [allowed,Bool.and_eq_true] at rule
  unfold Discipline.checked
  rw [decode_marker]
  have eq {w : Nat → Nat} (a : Action p w) : aligned l p (full p a) = aligned l p a := by
    cases a <;> try rfl
    case publish k _ => cases k <;> rfl
  exact ⟨rule.1.1,by rw [eq]; exact rule.1.2⟩

def changes (l : Rewrite.Layout) (ps : List Range) (d : Mask) (xs : List (Instruction w)) :=
  Batch.changeCode l d (expand ps xs)

theorem unit (l : Rewrite.Layout) (ps : List Range) (d : Mask) (u : FiniteUnit) :
    revised (changes l ps d) u = Rewrite.unit l d (revised (expand ps) u) := by
  have ext (a b : FiniteUnit) (v : a.code = b.code) (h : a.keys = b.keys) : a = b := by
    cases a; cases b
    cases v; cases h
    rfl
  refine ext _ _ ?_ rfl
  suffices (revised (changes l ps d) u).code.blocks =
      (Rewrite.unit l d (revised (expand ps) u)).code.blocks from
    congrArg (fun blocks => {u.code with blocks}) this
  funext pc
  simp only [revised,Rewrite.unit,Visibility.apply,Visibility.rewrite,Option.map_map]
  rfl

#print axioms dense_valid
#print axioms sparse_valid
#print axioms unit
end Optimizer.Sir.Execution.Parallel.Lazy.Lift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Lift
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection actions)
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


open Sequence

/-- The original graph supplies the flags at the cut, even if the
    intermediate kernel has changed both instruction lists. -/
def PairProof (four : Bool) (l : Rewrite.Layout) (p : Range) (R : WorldRel)
    (ev ap : FiniteUnit) :=
  ∃ P, Sequence.Local l.toGraph (fun o => o = l.object p.src) P ∧
    Piece (Dense.visible p) R P (lower four ev.code)
      (lower four (Rewrite.unit l (Dense.select l p) ev).code) ∧
    Piece (Dense.visible p) P (Dense.visible p) (lower four ap.code)
      (lower four (Rewrite.unit l (Dense.select l p) ap).code)

def prior (l : Rewrite.Layout) (ps : List Range) (d : Mask) (u : FiniteUnit) :=
  Rewrite.unit l d (revised (expand ps) u)

theorem prior_edits (flow : Flow g p) (r : Locations l p) (source : g.layout = l.toGraph)
    (ok : Valid l p g flow.decode) (free : d (l.object p.src) = false)
    (edit : ∀ {w} (xs : List (Instruction w)), Related l p (flow.decode xs) (expand ps xs)) :
    PairProof four l p flow.entry (prior l ps d g.evaluation) (prior l ps d g.application) := by
  have localState := local_cut g p flow.seen (by rw [source]; exact r.same)
  unfold affected at localState
  rw [source] at localState
  have pairStep := result (four := four) flow (changes l ps d) ok
    (fun xs => (edit xs).trans (edit_others r free _)) r
  simp only [unit] at pairStep
  exact ⟨_,localState,pairStep false,pairStep true⟩

theorem dense_pair (ok : Checks.Accepted l g p) (free : d (l.object p.src) = false)
    (valid : layout l ps) (miss : l.object p.src ∉ Batch.objects l ps) :
    PairProof four l p (Dense.visible p) (prior l ps d g.evaluation) (prior l ps d g.application) :=
  prior_edits (dense g p (Checks.accepted ok)) (locations _ _ ok.regions) ok.layout
    (dense_valid ok) free (skip (locations _ _ ok.regions) valid miss)

theorem sparse_pair (ok : Accepted l g p) (free : d (l.object p.src) = false)
    (valid : layout l ps) (present : p ∈ ps) (distinct : (Batch.objects l ps).Nodup) :
    PairProof four l p (seeded p) (prior l ps d g.evaluation) (prior l ps d g.application) :=
  prior_edits (flow ok) ok.region.locations ok.layout (sparse_valid ok) free
    (unique ok.region.locations valid present distinct)

#print axioms prior_edits
#print axioms dense_pair
#print axioms sparse_pair
end Optimizer.Sir.Execution.Parallel.Lazy.Lift
