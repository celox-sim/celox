import SirEventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Projected.Merge
variable {p i base : Nat} {g h : Flow}

theorem below {xs : List Nat} (mem : p ∈ xs) : p < bound xs := by
  rw [merge_bound,merge_highest]
  cases high : xs.max? with
  | none => exact False.elim (List.ne_nil_of_mem mem (List.max?_eq_none_iff.mp high))
  | some v => exact Nat.lt_succ_of_le ((List.max?_eq_some_iff.mp high).2 _ mem)

def shift (base : Nat) (ps : Option (List Nat)) :=
  ps.map fun xs => xs.map (· + base)

def wire (dst : Nat) : Option (List Nat) → Option (List Nat)
  | none => some [dst]
  | next => next

def space (g : Flow) := bound g.keys

def together (g h : Flow) := g.keys ++ h.keys.map (· + space g)

theorem split (g h : Flow) : p ∈ together g h ↔
    p ∈ g.keys ∨ ∃ q ∈ h.keys, q + space g = p := by
  simp [together]

theorem unique (g h : Flow) : (together g h).Nodup := by
  unfold together
  apply List.nodup_append.mpr
  refine ⟨g.distinct,h.distinct.map (· + space g)
    (fun _ _ ne eq => ne (Nat.add_right_cancel eq)),?_⟩
  intro a ha b hb
  obtain ⟨q,_,rfl⟩ := List.mem_map.mp hb
  have lt : a < space g := below ha
  omega

theorem ahead (g : Flow) (m : p ∈ g.keys) (out : Nat) :
    ((wire out (g.next p)).getD []) ⊆ g.keys ++ [out] := by
  have h := g.closed p m
  cases eq : g.next p with
  | none => simp [wire]
  | some ps =>
    rw [eq] at h
    exact fun _ hh => List.mem_append_left _ (h hh)

theorem behind (g : Flow) (m : p ∈ g.keys) (b : Nat) :
    ((shift b (g.next p)).getD []) ⊆ g.keys.map (· + b) := by
  have h := g.closed p m
  cases eq : g.next p with
  | none => simp [shift]
  | some ps =>
    rw [eq] at h
    intro y mem
    obtain ⟨_,hy,rfl⟩ := List.mem_map.mp mem
    exact List.mem_map_of_mem (h hy)
#print axioms below
#print axioms split
#print axioms unique
#print axioms ahead
#print axioms behind
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Projected.Merge
variable {p i base : Nat} {g h : Flow}

def splice (g h : Flow) : Flow where
  keys := together g h
  entry := g.entry
  ops pc := if pc < space g then g.ops pc else h.ops (pc - space g)
  next pc :=
    if pc < space g then wire (h.entry + space g) (g.next pc)
    else shift (space g) (h.next (pc - space g))
  distinct := unique g h
  start := List.mem_append_left _ g.start
  closed := by
    intro pc mem y hy
    rcases (split g h).mp mem with head | ⟨q,tail,rfl⟩
    · have lt : pc < space g := below head
      rw [if_pos lt] at hy
      rcases List.mem_append.mp (ahead g head _ hy) with localKey | linked
      · exact List.mem_append_left _ localKey
      · rw [List.mem_singleton] at linked
        exact (split g h).mpr (.inr ⟨_,h.start,linked.symm⟩)
    · rw [if_neg (by omega),Nat.add_sub_cancel] at hy
      exact List.mem_append_right _ (behind h tail _ hy)

theorem left (g h : Flow) (m : p ∈ g.keys) :
    p ∈ (splice g h).keys ∧ (splice g h).ops p = g.ops p ∧
      (splice g h).next p = wire (h.entry + space g) (g.next p) := by
  have lt : p < space g := below m
  exact ⟨List.mem_append_left _ m,if_pos lt,if_pos lt⟩

theorem right (g h : Flow) (m : p ∈ h.keys) :
    p + space g ∈ (splice g h).keys ∧ (splice g h).ops (p + space g) = h.ops p ∧
      (splice g h).next (p + space g) = shift (space g) (h.next p) := by
  have ge : ¬ p + space g < space g := by omega
  refine ⟨(split g h).mpr (.inr ⟨_,m,rfl⟩),?_⟩
  simp [splice,ge]

theorem renamed (b c : Nat) (ns : Option (List Nat)) :
    shift c (shift b ns) = shift (b+c) ns := by
  cases ns <;> simp [shift,List.map_map,Function.comp_def,Nat.add_assoc]

theorem shifted_wire (b dst : Nat) (ns : Option (List Nat)) :
    shift b (wire dst ns) = wire (dst+b) (shift b ns) := by
  cases ns <;> rfl
#print axioms left
#print axioms right
#print axioms renamed
#print axioms shifted_wire
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Projected.Merge
variable {p i base : Nat} {g h : Flow}

variable (l : Layout)

def remaining : List FiniteUnit → Option Flow
  | [] => none
  | u :: us =>
    let g := unit l u
    some (match remaining us with
      | none => g
      | some h => splice g h)

def offset : List FiniteUnit → Nat
  | [] => 0
  | u :: us => offset us + space (unit l u)

def continuation (us : List FiniteUnit) (b : Nat) := us.head?.map fun u => u.code.entry + b

def connect (dst : Option Nat) (ns : Option (List Nat)) :=
  match dst with
  | some x => wire x ns
  | none => ns

theorem prepend (u : FiniteUnit) (us : List FiniteUnit) :
    ∃ z, remaining l (u::us) = some z ∧ z.entry = u.code.entry := by
  rw [remaining]
  cases remaining l us <;> exact ⟨_,rfl,rfl⟩

theorem first_entry (us : List FiniteUnit) (eq : remaining l us = some g) :
    (us[first]?).map (fun u => u.code.entry) = some g.entry := by
  cases us with
  | nil => cases eq
  | cons u us =>
    obtain ⟨z,r,e⟩ := prepend l u us
    cases Option.some.inj (r.symm.trans eq)
    rw [merge_first,e]
    rfl

theorem one (u : FiniteUnit) (us : List FiniteUnit)
    (yes : Projected.Merge.singleton (u::us).length) :
    remaining l (u::us) = some (unit l u) := by
  rw [merge_singleton] at yes
  cases us with
  | nil => rfl
  | cons => simp at yes

theorem next_entry (pre post : List FiniteUnit) (u : FiniteUnit) (b : Nat) :
    let all := pre ++ u :: post
    let index := pre.length
    (if finalUnit index all.length then none else
        all[following index]?.map fun v => v.code.entry + b) =
      continuation post b := by
  simp only [merge_final,merge_following,List.length_append,List.length_cons]
  rw [List.getElem?_append_right (by omega),Nat.add_sub_cancel_left]
  cases post <;> simp [continuation]

theorem connected (us : List FiniteUnit) (b s : Nat) (ns : Option (List Nat)) :
    shift s (connect (continuation us b) ns) =
      connect (continuation us (b+s)) (shift s ns) := by
  cases us <;> simp [continuation,connect,shifted_wire,Nat.add_assoc]

theorem shifted_zero (ns : Option (List Nat)) : shift 0 ns = ns := by
  cases ns <;> simp [shift]
#print axioms prepend
#print axioms first_entry
#print axioms one
#print axioms next_entry
#print axioms connected
#print axioms shifted_zero
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Projected.Merge
variable {p i base : Nat} {g h : Flow}

variable (l : Layout) (u : FiniteUnit) (pre post : List FiniteUnit)

def resume := continuation post (offset l pre + space (unit l u))

/-- At every occurrence, retain all local edges and memory events.
    A normal return is connected to the next renumbered entry, if any. -/
theorem placement (eq : remaining l (pre ++ u :: post) = some g)
    (key : p ∈ (unit l u).keys) :
    let b := offset l pre
    p + b ∈ g.keys ∧ g.ops (p + b) = (unit l u).ops p ∧
      g.next (p + b) = connect (resume l u pre post) (shift b ((unit l u).next p)) := by
  induction pre generalizing g with
  | nil =>
    cases post with
    | nil =>
      have e : unit l u = g := Option.some.inj eq
      subst g
      simp [resume,continuation,connect,offset,shifted_zero,key]
    | cons v vs =>
      obtain ⟨h,r,e⟩ := prepend l v vs
      rw [List.nil_append,remaining,r] at eq
      cases Option.some.inj eq
      simpa [resume,continuation,connect,offset,shifted_zero,e] using left (unit l u) h key
  | cons v vs ih =>
    have r : ∃ h, remaining l (vs ++ u :: post) = some h := by
      cases vs with
      | nil =>
        exact (prepend l u post).imp fun _ h => h.1
      | cons z zs =>
        exact (prepend l z (zs ++ u :: post)).imp fun _ h => h.1
    obtain ⟨h,r⟩ := r
    rw [List.cons_append,remaining,r] at eq
    cases Option.some.inj eq
    obtain ⟨m,ops,next⟩ := ih r
    obtain ⟨inside,copied,targets⟩ := right (unit l v) h m
    dsimp only [offset]
    rw [← Nat.add_assoc]
    refine ⟨inside,copied.trans ops,?_⟩
    rw [targets,next]
    unfold resume
    rw [offset,connected,renamed,Nat.add_right_comm (offset l vs) (space (unit l u))]

theorem original {b : Block u.code.width} (hit : u.code.blocks p = some b)
    (eq : remaining l (pre ++ u :: post) = some g) :
    let k := p + offset l pre
    k ∈ g.keys ∧ g.ops k = b.instructions.flatMap (events l) ∧
      g.next k = connect (resume l u pre post) (shift (offset l pre) (route b.term)) := by
  obtain ⟨key,next,ops⟩ := block l u hit
  simpa only [next,ops] using placement l u pre post eq key

theorem lifted {b : Block u.code.width} (hit : u.code.blocks p = some b)
    (eq : remaining l (pre ++ u :: post) = some g)
    {s : Frame u.code.width} {e : Edge} (selected : choose b.term s = .inl e) :
    e.target + offset l pre ∈ (g.next (p + offset l pre)).getD [] := by
  have selected := chosen selected
  rw [(original l u pre post hit eq).2.2]
  cases r : route b.term with
  | none => simp [r] at selected
  | some ns =>
    rw [r] at selected
    cases resume l u pre post <;> exact List.mem_map_of_mem selected
#print axioms placement
#print axioms original
#print axioms lifted
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Projected.Merge
variable {p i base : Nat} {g h : Flow}

variable (l : Layout) (u : FiniteUnit) (pre post : List FiniteUnit)
variable {b : Block u.code.width}

theorem error_stop (hit : u.code.blocks p = some b) {e : Int} (term : b.term = .error e)
    (eq : remaining l (pre ++ u :: post) = some g) :
    g.next (p + offset l pre) = some [] := by
  rw [(original l u pre post hit eq).2.2,term]
  cases resume l u pre post <;> rfl

theorem last_return (hit : u.code.blocks p = some b) (term : b.term = .ret)
    (eq : remaining l (pre ++ [u]) = some g) :
    g.next (p + offset l pre) = none := by
  rw [(original l u pre [] hit eq).2.2,term]
  rfl

theorem link_return (hit : u.code.blocks p = some b) (term : b.term = .ret)
    (v : FiniteUnit) (eq : remaining l (pre ++ u :: v :: post) = some g) :
    g.next (p + offset l pre) = some [v.code.entry + offset l (pre ++ [u])] := by
  have add : offset l (pre ++ [u]) = offset l pre + space (unit l u) := by
    clear eq
    induction pre with
    | nil => rfl
    | cons x xs ih =>
      rw [List.cons_append,offset,ih,offset,Nat.add_right_comm]
  rw [(original l u pre (v::post) hit eq).2.2,term,add]
  rfl

theorem full_index (hit : u.code.blocks p = some b) (term : b.term = .ret)
    (eq : remaining l (pre ++ u :: post) = some g) :
    let all := pre ++ u :: post
    let i := pre.length
    g.next (p + offset l pre) =
      if finalUnit i all.length then none else
        all[following i]?.map fun v => [v.code.entry + (offset l pre + space (unit l u))] := by
  have key := next_entry pre post u (offset l pre + space (unit l u))
  dsimp only at key ⊢
  rw [(original l u pre post hit eq).2.2,term]
  unfold resume
  rw [← key]
  split
  · rfl
  · cases (pre ++ u :: post)[following pre.length]? <;> rfl
#print axioms error_stop
#print axioms last_return
#print axioms link_return
#print axioms full_index
end Optimizer.Sir.Execution.EventGraph
