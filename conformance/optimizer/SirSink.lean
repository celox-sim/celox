import SirCommit
import SirDce
import SirVisibility

namespace Optimizer.Sir.Execution.Publication
open SplitCommit Projected
variable {w : Nat → Nat} {p : Range} {s t : Frame w}

def written (xs : List (Nat × Nat)) (i : Nat) :=
  ∃ x ∈ xs, x.1 ≤ i ∧ i < x.1 + x.2

theorem cover {limit off bits : Nat} {xs ys : List (Nat × Nat)}
    (perm : xs.Perm ys) (guard : coversCommit limit off bits ys) (i : Nat) :
    written xs i ↔ off ≤ i ∧ i < off + bits := by
  have same : written xs i ↔ written ys i := by simp only [written, perm.mem_iff]
  rw [same]
  clear perm same xs
  induction ys generalizing off bits with
  | nil =>
    have := (covers_nil ..).mp guard
    simp [written, this]
  | cons y ys ih =>
    obtain ⟨start, n⟩ := y
    obtain ⟨rfl, _, bound, _, rest⟩ := (covers_step ..).mp guard
    have next := ih rest
    simp only [written, List.mem_cons, or_and_right, exists_or, exists_eq_left] at next ⊢
    grind only

inductive Action (p : Range) (w : Nat → Nat) where
  | stage (off bits r : Nat) (fit : bits ≤ w r)
  | other (i : Instruction w) (ok : Safe p i)

def pieces (p : Range) (w : Nat → Nat) : Action p w → List (Nat × Nat)
  | .stage k n .. => [(k,n)]
  | .other .. => []

def ranges (xs : List (Action p w)) := xs.flatMap (pieces p w)

def lower (dest : Nat) : Action p w → Instruction w
  | .stage k n r fit => .store dest k n r fit
  | .other i _ => i

def Agrees (p : Range) (s t : Frame w) (i : Nat) := s.world p.src i = t.world p.dst i

structure Progress (p : Range) (parts : List (Nat × Nat)) (s t : Frame w)
    (a b : Outcome w) : Prop where
  events : a.1 = b.1
  left : a.2.2 = none
  right : b.2.2 = none
  apart : Apart p a.2.1 b.2.1
  data : ∀ i, p.inside i → written parts i ∨ Agrees p s t i → Agrees p a.2.1 b.2.1 i

theorem advance (four : Bool) (signed : Nat → Bool) (x : Action p w) (h : Apart p s t)
    (bound : ∀ i, written (pieces p w x) i → p.inside i) :
    Progress p (pieces p w x) s t (execute four signed (lower p.src x) s)
      (execute four signed (lower p.dst x) t) := by
  cases x with
  | other inst ok =>
    obtain ⟨events, l, r, rel, ls, rs⟩ := safe_step ok four signed h
    refine ⟨events, l, r, rel, ?_⟩
    intro i hi h
    rcases h with hit | prev
    · simp [written, pieces] at hit
    · exact (ls p.src i ⟨.inl rfl, hi⟩).trans (prev.trans (rs p.dst i ⟨.inr rfl, hi⟩).symm)
  | stage k n r fit =>
    refine ⟨rfl, rfl, rfl, ⟨h.regs, ?_⟩, ?_⟩
    · intro a i outside
      have gap (hit : a = p.src ∨ a = p.dst) (lo : k ≤ i) (high : i < k+n) : False :=
        outside ⟨hit, bound i ⟨(k,n), List.mem_cons_self, lo, high⟩⟩
      simp only [lower, execute, store]
      rw [if_neg (fun h => gap (.inl h.1) h.2.1 h.2.2),
          if_neg (fun h => gap (.inr h.1) h.2.1 h.2.2)]
      exact h.memory a i outside
    · intro i _ old
      simp only [Agrees, lower, execute, store, h.regs, true_and]
      split
      · rfl
      · rename_i outside
        rcases old with hit | prev
        · simp [written, pieces] at hit
          contradiction
        · exact prev

theorem progress (four : Bool) (signed : Nat → Bool) (xs : List (Action p w))
    (h : Apart p s t) (bound : ∀ i, written (ranges xs) i → p.inside i) :
    Progress p (ranges xs) s t (body four signed (xs.map (lower p.src)) s)
      (body four signed (xs.map (lower p.dst)) t) := by
  induction xs generalizing s t with
  | nil =>
    refine ⟨rfl, rfl, rfl, h, fun i _ old => ?_⟩
    exact old.resolve_left (by simp [ranges, written])
  | cons x xs ih =>
    have hit (i) : written (ranges (x :: xs)) i ↔
        written (pieces p w x) i ∨ written (ranges xs) i := by
      simp only [ranges, List.flatMap_cons, written, List.mem_append, or_and_right, exists_or]
    have first := advance four signed x h fun i hi => bound i ((hit i).mpr (.inl hi))
    have next := ih first.apart fun i hi => bound i ((hit i).mpr (.inr hi))
    simp only [List.map_cons, body, first.left, first.right]
    refine ⟨by simp only [first.events, next.events], next.left, next.right, next.apart, ?_⟩
    intro i hi old
    apply next.data i hi
    rw [hit] at old
    rcases old with (a | b) | prev
    · exact .inr (first.data i hi (.inl a))
    · exact .inl b
    · exact .inr (first.data i hi (.inr prev))

def publish (p : Range) : Instruction w := .commit p.src p.dst p.off p.bits []

/-- Only the private WORKING range can differ at the end of the rewrite. -/
structure Visible (p : Range) (a b : Outcome w) : Prop where
  events : a.1 = b.1
  status : a.2.2 = b.2.2
  regs : a.2.1.regs = b.2.1.regs
  memory : ∀ addr i, ¬(addr = p.src ∧ p.inside i) → a.2.1.world addr i = b.2.1.world addr i

def Range.publicCell (p : Range) : Visibility.Live := fun a i => ¬(a = p.src ∧ p.inside i)

theorem forward (four : Bool) (signed : Nat → Bool) (xs : List (Action p w))
    (initial : Visibility.Agree p.publicCell s t)
    {sorted limit} (perm : (ranges xs).Perm sorted)
    (guard : coversCommit limit p.off p.bits sorted) :
    Visible p (body four signed (xs.map (lower p.src) ++ [publish p]) s)
      (body four signed (xs.map (lower p.dst)) t) := by
  have before : Apart p s t := ⟨initial.regs, fun a i hx =>
    initial.world a i (fun eq => hx ⟨.inl eq.1, eq.2⟩)⟩
  have h := progress four signed xs before fun i => (cover perm guard i).mp
  rw [body_append]
  simp only [h.left, body, publish, execute, List.isEmpty_nil, ↓reduceIte, List.append_nil]
  refine ⟨h.events, h.right.symm, h.apart.regs, ?_⟩
  intro a i outside
  simp only
  rw [show ∀ m : Memory, store m p.dst p.off p.bits (fun i => m p.src (p.off+i)) a i =
      if a = p.dst ∧ p.off ≤ i ∧ i < p.off + p.bits then m p.src i else m a i from fun m => cell m ..]
  split
  · rename_i atDst
    rw [atDst.1]
    exact h.data i atDst.2 (.inl ((cover perm guard i).mpr atDst.2))
  · rename_i notDst
    exact h.apart.memory a i (by simp only [Range.privateCell, Range.inside] at *; grind only)

theorem sim (xs : List (Action p w)) {sorted limit} (perm : (ranges xs).Perm sorted)
    (guard : coversCommit limit p.off p.bits sorted) :
    Visibility.Sim p.publicCell (xs.map (lower p.src) ++ [publish p]) (xs.map (lower p.dst)) := by
  intro four signed s t h
  obtain ⟨events, status, regs, world⟩ := forward four signed xs h perm guard
  exact ⟨events, status, regs, world⟩

/-- Connect the Rust exclusive-reader scan to the observation omitted
    above. Every other read of the staged object gets identical data. -/
theorem read_after {a b : Outcome w} (h : Visible p a b) {pre post : List ReadRanges.Range}
    (selected : (p.off, p.off + p.bits) ∈
      ReadRanges.exclusive (pre ++ (p.off, p.off + p.bits) :: post))
    {q : ReadRanges.Range} (other : q ∈ pre ++ post) {i : Nat} (read : ReadRanges.has i q) :
    a.2.1.world p.src i = b.2.1.world p.src i := by
  apply h.memory
  rintro ⟨_, inside⟩
  exact ReadRanges.other_reads selected (i := i) (decide_eq_true inside) q other read

#print axioms read_after
#print axioms cover
#print axioms advance
#print axioms progress
#print axioms forward
#print axioms sim
end Optimizer.Sir.Execution.Publication

/- optimize_commit_sinking for exact register stores. Move a publication
   from a join into every predecessor, leaving the staged value intact.
   Frames can differ for one CFG edge, including on paths through loops. -/
namespace Optimizer.Sir.Execution.Sink
open Publication SplitCommit

variable {w : Nat → Nat} {p : Range}

def early (p : Range) (s : Frame w) : Frame w :=
  {s with world := copy s.world p.src p.dst p.off p.bits}

private theorem apart (p : Range) (s : Frame w) : Apart p s (early p s) := by
  refine ⟨rfl, ?_⟩
  intro a i h
  simp only [early, cell]
  rw [if_neg (fun ht => h ⟨.inr ht.1, ht.2⟩)]

private theorem frame_eq {s t : Frame w} (regs : s.regs = t.regs) (world : s.world = t.world) :
    s = t := by cases s; cases t; simp_all only

private theorem commutes {xs : List (Instruction w)} (ok : ∀ i ∈ xs, Safe p i)
    (four : Bool) (signed : Nat → Bool) (s : Frame w) :
    body four signed xs (early p s) =
      ((body four signed xs s).1, early p (body four signed xs s).2.1, none) := by
  obtain ⟨events, _, r, rel, ls, rs⟩ := safe_body ok four signed (apart p s)
  refine Prod.ext events.symm (Prod.ext ?_ r)
  refine frame_eq rel.regs.symm ?_
  funext a i
  conv => rhs; simp only [early, cell]
  split
  · rename_i hit
    rw [rs a i ⟨.inr hit.1, hit.2⟩, ls p.src i ⟨.inl rfl, hit.2⟩]
    simp only [early, cell, if_pos hit]
  · rename_i miss
    by_cases hs : p.privateCell a i
    · rw [rs a i hs, ls a i hs]
      simp only [early, cell, if_neg miss]
    · exact rel.memory a i hs |>.symm

theorem join_body {pre : List (Instruction w)} (ok : ∀ i ∈ pre, Safe p i)
    (post : List (Instruction w)) (four : Bool) (signed : Nat → Bool) (s : Frame w) :
    body four signed (pre ++ publish p :: post) s =
      body four signed (pre ++ post) (early p s) := by
  have noExit := (safe_body ok four signed (Apart.refl p s)).2.1
  rw [body_append, body_append, commutes ok]
  simp only [noExit, body, publish, execute, List.isEmpty_nil, ↓reduceIte, List.nil_append]
  rfl

/-- Syntactic last-writer certificate. The remaining instructions leave
    both the staged value and its defining register available at the jump. -/
structure Source (p : Range) (w : Nat → Nat) where
  reg : Nat
  fit : p.bits ≤ w reg

def Source.store (r : Source p w) (a : Nat) : Instruction w :=
  .store a p.off p.bits r.reg r.fit

def Source.matchesBlock (r : Source p w) (xs : List (Instruction w)) :=
  ∃ pre rest, xs = pre ++ r.store p.src :: rest ∧
    ∀ i ∈ rest, Safe p i ∧ (Dce.info i).dst ≠ some r.reg

def Holds (r : Source p w) (s : Frame w) :=
  ∀ i, p.inside i → s.world p.src i = unpack (s.regs r.reg) (i - p.off)

private theorem held {r : Source p w} {xs : List (Instruction w)}
    (ok : ∀ i ∈ xs, Safe p i ∧ (Dce.info i).dst ≠ some r.reg)
    (four : Bool) (signed : Nat → Bool) {s : Frame w} (h : Holds r s) :
    Holds r (body four signed xs s).2.1 := by
  induction xs generalizing s with
  | nil => exact h
  | cons i xs ih =>
    obtain ⟨safe, fresh⟩ := ok i List.mem_cons_self
    obtain ⟨_, noExit, _, _, keep, _⟩ := safe_step safe four signed (Apart.refl p s)
    have reg : (execute four signed i s).2.1.regs r.reg = s.regs r.reg := by
      cases safe <;> simp [Dce.info, Dce.pureDef, Dce.effect] at fresh <;>
        simp [execute, write, fresh]
    simp only [body, noExit]
    apply ih (fun i hi => ok i (List.mem_cons_of_mem _ hi))
    intro j hj
    rw [keep p.src j ⟨.inl rfl, hj⟩, reg]
    exact h j hj

theorem direct {r : Source p w} {s : Frame w} (h : Holds r s)
    (four : Bool) (signed : Nat → Bool) :
    execute four signed (r.store p.dst) s = ([], early p s, none) := by
  have same : store s.world p.dst p.off p.bits (unpack (s.regs r.reg)) =
      copy s.world p.src p.dst p.off p.bits := by
    funext a i
    rw [cell]
    unfold store
    split
    · rename_i hit
      exact (h i hit.2).symm
    · rfl
  simp only [Source.store, execute, early, same]

theorem pred_body {r : Source p w} {xs : List (Instruction w)}
    (ok : r.matchesBlock xs) (four : Bool) (signed : Nat → Bool) (s : Frame w) :
    body four signed (xs ++ [r.store p.dst]) s =
      let (es, t, status) := body four signed xs s
      (es, if status.isSome then t else early p t, status) := by
  obtain ⟨pre, rest, rfl, keep⟩ := ok
  rw [body_append]
  simp only
  split
  · rename_i stop
    rw [stop]
    rfl
  · rename_i done
    have h : Holds r (body four signed (pre ++ r.store p.src :: rest) s).2.1 := by
      rw [body_append] at done ⊢
      cases hp : (body four signed pre s).2.2 with
      | some c => simp [hp] at done
      | none =>
        simp only [hp, body, Source.store, execute]
        apply held keep four signed
        intro i hi
        simp [store, hi.1, hi.2]
    simp only [body, direct h, List.append_nil, done]
    rfl

#print axioms join_body
#print axioms direct
#print axioms pred_body
end Optimizer.Sir.Execution.Sink

namespace Optimizer.Sir.Execution.Sink
open Publication (Safe publish)
variable {u : FiniteUnit}

/-- Evidence consists only of IR shapes, register uses and disjoint
    address ranges. The planner supplies no facts about execution. -/
structure Plan (u : FiniteUnit) where
  range : Publication.Range
  join : Nat
  notEntry : u.code.entry ≠ join
  pre : List (Instruction u.code.width)
  post : List (Instruction u.code.width)
  block : Block u.code.width
  existsJoin : u.code.blocks join = some block
  code : block.instructions = pre ++ publish range :: post
  safe : ∀ i ∈ pre, Safe range i
  sources : Nat → Option (Source range u.code.width)
  incoming : ∀ pc b, u.code.blocks pc = some b → ∀ e ∈ successors b.term,
    e.target = join → pc ≠ join ∧ sources pc ≠ none
  pred : ∀ pc b, u.code.blocks pc = some b → ∀ r, sources pc = some r →
    r.matchesBlock b.instructions ∧ ∃ e, b.term = .jump e ∧ e.target = join

namespace Plan
variable (q : Plan u)

def edit (pc : Nat) (b : Block u.code.width) : Block u.code.width :=
  {b with instructions :=
    if pc = q.join then q.pre ++ q.post
    else match q.sources pc with
      | none => b.instructions
      | some r => b.instructions ++ [r.store q.range.dst]}

def rewrite : ExecutionUnit :=
  {u.code with blocks := fun pc => (u.code.blocks pc).map (q.edit pc)}

def apply : FiniteUnit where
  code := q.rewrite
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨orig, h, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers pc orig h
  valid := by
    have same : layout q.rewrite = layout u.code := by
      funext pc
      simp only [layout, rewrite, Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact u.valid

def entered (pc : Nat) (s : Frame u.code.width) :=
  if pc = q.join then early q.range s else s

def departing (k : Terminator) (s : Frame u.code.width) :=
  match choose k s with
  | .inr _ => s
  | .inl e => q.entered e.target s

def rel (pc : Nat) (s : Frame u.code.width) (pc' : Nat) (t : Frame u.code.width) :=
  pc = pc' ∧ t = q.entered pc s

variable {pc : Nat} {b : Block u.code.width}

private theorem unchanged (hb : u.code.blocks pc = some b)
    (skip : pc = q.join ∨ q.sources pc = none) (s : Frame u.code.width) :
    q.departing b.term s = s := by
  unfold departing
  split
  · rfl
  · rename_i e h
    apply if_neg
    intro hit
    obtain ⟨ne, someSrc⟩ := q.incoming _ _ hb _ (choose_mem h) hit
    exact skip.elim ne someSrc

theorem body_edit (hb : u.code.blocks pc = some b) (four : Bool) (s : Frame u.code.width) :
    body four u.code.signed (q.edit pc b).instructions (q.entered pc s) =
      let (es, t, status) := body four u.code.signed b.instructions s
      (es, if status.isSome then t else q.departing b.term t, status) := by
  simp only [edit, entered]
  by_cases join : pc = q.join
  · have eq : b = q.block := Option.some.inj (hb.symm.trans (join ▸ q.existsJoin))
    subst b
    simp only [if_pos join, q.code, q.unchanged hb (.inl join), ite_self]
    rw [join_body q.safe]
  · simp only [if_neg join]
    cases src : q.sources pc with
    | none =>
      simp only [q.unchanged hb (.inr src), ite_self]
    | some r =>
      obtain ⟨ready, e, term, target⟩ := q.pred _ _ hb _ src
      rw [pred_body ready]
      simp only [departing, term, choose, entered, target, ↓reduceIte]

private theorem transfer_entered (dest : Nat) {ps args : List Nat}
    (fit : ps.map u.code.width = args.map u.code.width)
    (s l : Frame u.code.width) :
    ∃ t, transfer s ps args l = some t ∧
      transfer (q.entered dest s) ps args (q.entered dest l) = some (q.entered dest t) := by
  induction ps generalizing args l with
  | nil => cases args with
    | nil => exact ⟨l, rfl, rfl⟩
    | cons => contradiction
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons a args =>
      obtain ⟨eq, rest⟩ := List.cons.inj fit
      have regs : (q.entered dest s).regs = s.regs := by unfold entered; split <;> rfl
      have write_eq (v : Word (u.code.width p)) :
          write id (q.entered dest l) p v = q.entered dest (write id l p v) := by
        unfold entered
        split <;> rfl
      simp only [transfer, eq.symm, ↓reduceDIte, regs, write_eq]
      exact ih rest _

theorem finish_edit (hb : u.code.blocks pc = some b) (s : Frame u.code.width) :
    ControlRel q.rel (finish u.code b.term s)
      (finish q.rewrite b.term (q.departing b.term s)) := by
  have same : choose b.term (q.departing b.term s) = choose b.term s := by
    have regs : (q.departing b.term s).regs = s.regs := by
      unfold departing
      split
      · rfl
      · unfold entered; split <;> rfl
    generalize b.term = k at regs ⊢
    cases k <;> simp only [choose, regs]
  simp only [finish, rewrite, same]
  unfold departing
  cases h : choose b.term s with
  | inr => exact .exit _ rfl
  | inl e =>
    obtain ⟨t, ht, fit⟩ := FiniteUnit.target_block hb (choose_mem h)
    obtain ⟨x, left, right⟩ := q.transfer_entered e.target fit s s
    simp only [ht, Option.map_some, Option.bind_some, edit, left, right]
    exact .go ⟨rfl, rfl⟩

theorem sound (four : Bool) : Related (lower four u.code) (lower four q.rewrite) := by
  refine ⟨q.rel, by simp [lower, signature, rewrite, edit, Option.map_map, Function.comp_def], by rintro _ _ rfl _; exact ⟨rfl, (if_neg q.notEntry).symm⟩, ?_⟩
  rintro pc s _ _ ⟨rfl, rfl⟩
  simp only [lower, rewrite]
  cases hb : u.code.blocks pc with
  | none =>
    have ne : pc ≠ q.join := by rintro rfl; rw [q.existsJoin] at hb; contradiction
    simp only [Option.map_none, entered, if_neg ne]
    exact ⟨trivial, .exit _ rfl⟩
  | some b =>
    simp only [Option.map_some, q.body_edit hb]
    refine ⟨trivial, ?_⟩
    cases h : (body four u.code.signed b.instructions s).2.2 with
    | none => exact q.finish_edit hb _
    | some => exact .exit _ rfl

#print axioms body_edit
#print axioms finish_edit
#print axioms sound
end Plan
end Optimizer.Sir.Execution.Sink

/- An executable planner for a static Commit at (join, index). All
   preconditions of the simulation are derived from the input unit. -/
namespace Optimizer.Sir.Execution.Sink
open Publication (Range Safe publish)

variable {w : Nat → Nat} {p : Range} {u : FiniteUnit}

def separate (p : Range) (a k n : Nat) :=
  decide ((a ≠ p.src ∧ a ≠ p.dst) ∨ k + n ≤ p.off ∨ p.off + p.bits ≤ k)

private theorem disjoint {a k n} (h : separate p a k n) : p.disjoint a k n := by
  intro i l r
  simp only [separate, decide_eq_true_eq, Range.privateCell, Range.inside] at *
  omega

def safe (p : Range) : Instruction w → Bool
  | .imm .. | .runtimeEvent .. => true
  | .load d a k => separate p a k (w d)
  | .store a k n .. => separate p a k n
  | .commit a b k n [] => separate p a k n && separate p b k n
  | _ => false

theorem safe_ok {i : Instruction w} (h : safe p i) : Safe p i := by
  cases i with
  | imm => exact .imm ..
  | runtimeEvent => exact .notify ..
  | load => exact .load _ _ _ (disjoint h)
  | store => exact .store _ _ _ _ _ (disjoint h)
  | commit a b k n tr =>
    cases tr with
    | nil =>
      obtain ⟨ha, hb⟩ := Bool.and_eq_true_iff.mp h
      exact .commit _ _ _ _ (disjoint ha) (disjoint hb)
    | cons => contradiction
  | _ => contradiction

def exactStore (p : Range) : Instruction w → Option (Source p w)
  | .store a k n r fit =>
    if h : a = p.src ∧ k = p.off ∧ n = p.bits then
      some ⟨r, h.2.2 ▸ fit⟩
    else none
  | _ => none

private theorem exact_eq {i : Instruction w} {r : Source p w}
    (h : exactStore p i = some r) : i = r.store p.src := by
  cases i with
  | store a k n x fit =>
    simp only [exactStore] at h
    split at h
    · rename_i eq
      rcases eq with ⟨rfl, rfl, rfl⟩
      cases h
      rfl
    · contradiction
  | _ => contradiction

def find (p : Range) : List (Instruction w) → Option (Source p w)
  | [] => none
  | i :: rest =>
    match exactStore p i with
    | none => find p rest
    | some r =>
      if rest.all (fun j => safe p j && (Dce.info j).dst != some r.reg) then some r
      else find p rest

theorem find_ok {r : Source p w} {xs : List (Instruction w)}
    (h : find p xs = some r) : r.matchesBlock xs := by
  induction xs with
  | nil => contradiction
  | cons i xs ih =>
    have tail (h : find p xs = some r) : r.matchesBlock (i :: xs) := by
      obtain ⟨pre, rest, eq, ok⟩ := ih h
      exact ⟨i :: pre, rest, by rw [eq]; rfl, ok⟩
    rw [find] at h
    split at h
    · exact tail h
    · rename_i candidate eq
      split at h
      · rename_i check
        cases h
        refine ⟨[], xs, by rw [exact_eq eq]; rfl, ?_⟩
        intro j hj
        obtain ⟨ok, fresh⟩ := Bool.and_eq_true_iff.mp (List.all_eq_true.mp check j hj)
        exact ⟨safe_ok ok, bne_iff_ne.mp fresh⟩
      · exact tail h

def source (u : FiniteUnit) (join : Nat) (p : Range) (pc : Nat) :
    Option (Source p u.code.width) :=
  match u.code.blocks pc with
  | none => none
  | some b =>
    match b.term with
    | .jump e => if e.target = join then find p b.instructions else none
    | _ => none

theorem source_ok {join pc : Nat} {b : Block u.code.width} (hb : u.code.blocks pc = some b)
    {r : Source p u.code.width} (h : source u join p pc = some r) :
    r.matchesBlock b.instructions ∧ ∃ e, b.term = .jump e ∧ e.target = join := by
  simp only [source, hb] at h
  split at h
  · rename_i e k
    split at h
    · exact ⟨find_ok h, e, k, by assumption⟩
    · contradiction
  · contradiction

def allEdges (u : FiniteUnit) (join : Nat) (p : Range) :=
  u.keys.all fun pc =>
    match u.code.blocks pc with
    | none => true
    | some b => (successors b.term).all fun e =>
      e.target != join || (pc != join && (source u join p pc).isSome)

theorem all_edges {join : Nat} (h : allEdges u join p) (pc b) (hb : u.code.blocks pc = some b)
    (e : Edge) (he : e ∈ successors b.term) (hit : e.target = join) :
    pc ≠ join ∧ source u join p pc ≠ none := by
  have block := List.all_eq_true.mp h pc (u.covers _ _ hb)
  simp only [hb] at block
  cases value : source u join p pc <;> simpa [hit, value] using List.all_eq_true.mp block e he

def plan (join index : Nat) (u : FiniteUnit) : Option (Plan u) :=
  if entry : u.code.entry ≠ join then
    match hb : u.code.blocks join with
    | none => none
    | some b =>
      match code : b.instructions.drop index with
      | .commit src dst off bits [] :: post =>
        if h : src ≠ dst then
          let p : Range := ⟨src, dst, off, bits, h⟩
          if pre : (b.instructions.take index).all (safe p) then
            if edges : allEdges u join p then
              some {
                range := p
                join := join
                notEntry := entry
                pre := b.instructions.take index
                post := post
                block := b
                existsJoin := hb
                code := by
                  have eq := List.take_append_drop index b.instructions
                  rw [code] at eq
                  exact eq.symm
                safe := fun i hi => safe_ok (List.all_eq_true.mp pre i hi)
                sources := source u join p
                incoming := all_edges edges
                pred := fun _ _ hb _ hs => source_ok hb hs
              }
            else none
          else none
        else none
      | _ => none
  else none

theorem sound (join index : Nat) (u : FiniteUnit) (four : Bool) :
    Related (lower four u.code) (lower four (((plan join index u).map Plan.apply).getD u).code) := by
  cases plan join index u with
  | none => exact .refl _
  | some q => exact q.sound four

#print axioms find_ok
#print axioms all_edges
#print axioms sound
end Optimizer.Sir.Execution.Sink
