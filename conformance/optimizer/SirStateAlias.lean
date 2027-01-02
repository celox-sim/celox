import Projected

namespace Optimizer.Sir.StateAlias
open Projected.StateAlias

abbrev AliasState := Projected.StateAlias.State

variable {g : Edges} {base : Offsets} {s : AliasState} {a b c h i n : Nat}
  {keys path : List Nat} {result : Option Nat}

/-- The specification follows just the eligible edges. If one edge
    was rejected, the object at that point keeps its original home. -/
inductive Home (g : Edges) (base : Offsets) : Nat → Nat → Nat → Prop where
  | last {a h : Nat} (stop : g a = none) (found : base a = some h) : Home g base a h 0
  | more {a b h n : Nat} (next : g a = some b) (tail : Home g base b h n) :
      Home g base a h (n+1)

def Reaches (g : Edges) (base : Offsets) (a h : Nat) := ∃ n, Home g base a h n

theorem unique {k m} (left : Home g base a h n) (right : Home g base a k m) :
    h = k ∧ n = m := by
  induction left generalizing m with
  | last stop found =>
    cases right with
    | last _ other => exact ⟨Option.some.inj (found.symm.trans other),rfl⟩
    | more hit => simp [stop] at hit
  | more edge _ ih =>
    cases right with
    | last stop => simp [edge] at stop
    | more hit tail =>
      obtain rfl := Option.some.inj (edge.symm.trans hit)
      have eq := ih tail
      exact ⟨eq.1,congrArg Nat.succ eq.2⟩

theorem follow (edge : g a = some b) : Reaches g base a h ↔ Reaches g base b h := by
  constructor
  · rintro ⟨n,here⟩
    cases here with
    | last stop => simp [edge] at stop
    | more hit tail =>
      obtain rfl := Option.some.inj (edge.symm.trans hit)
      exact ⟨_,tail⟩
  · rintro ⟨_,tail⟩
    exact ⟨_,.more edge tail⟩

/-- Every pending key is strictly upstream of the current address. -/
inductive Prior (g : Edges) : Nat → Nat → Prop where
  | one {a b : Nat} (edge : g a = some b) : Prior g a b
  | extend {a b c : Nat} (path : Prior g a b) (edge : g b = some c) : Prior g a c

theorem Prior.same (p : Prior g a b) : Reaches g base a h ↔ Reaches g base b h := by
  induction p with
  | one edge => exact follow edge
  | extend _ edge ih => exact ih.trans (follow edge)

theorem Prior.longer (p : Prior g a b) (endAt : Home g base b h n) :
    ∃ m, n < m ∧ Home g base a h m := by
  induction p generalizing n with
  | one edge => exact ⟨_,Nat.lt_succ_self _,.more edge endAt⟩
  | extend _ edge ih =>
    obtain ⟨m,lt,here⟩ := ih (.more edge endAt)
    exact ⟨m,by omega,here⟩

theorem no_root (back : Prior g a a) : ¬Reaches g base a h := by
  rintro ⟨n,here⟩
  obtain ⟨_,lt,other⟩ := back.longer here
  exact (Nat.ne_of_lt lt) (unique here other).2

def Answer (g : Edges) (base : Offsets) (a : Nat) (result : Option Nat) :=
  ∀ h, result = some h ↔ Reaches g base a h

theorem terminal (stop : g a = none) : Answer g base a (base a) := by
  intro h
  refine ⟨fun eq => ⟨0,.last stop eq⟩,?_⟩
  rintro ⟨_,done⟩
  cases done with
  | last _ found => exact found
  | more edge => simp [stop] at edge

def Entry (g : Edges) (base : Offsets) (s : AliasState) (a : Nat) :=
  match s.resolved a with
  | none => s.offset a = base a
  | some r => g a ≠ none ∧ Answer g base a r ∧ s.offset a = r.or (base a)

def Valid (g : Edges) (base : Offsets) (s : AliasState) := ∀ a, Entry g base s a

structure Trail (g : Edges) (base : Offsets) (s : AliasState) (path : List Nat)
    (a : Nat) : Prop where
  pending : ∀ x ∈ path, s.resolved x = some none ∧ s.offset x = base x ∧ Prior g x a
  other : ∀ x, x ∉ path → Entry g base s x

theorem Trail.empty (ok : Valid g base s) (k : Nat) : Trail g base s [] k :=
  ⟨by simp,fun x _ => ok x⟩

theorem Trail.push (t : Trail g base s path a)
    (next : g a = some b) (fresh : s.resolved a = none) :
    Trail g base (mark s a) (path ++ [a]) b := by
  have new : a ∉ path := by
    intro mem
    have := (t.pending a mem).1
    simp [fresh] at this
  have old := t.other a new
  simp only [Entry,fresh] at old
  constructor
  · intro x hx
    rcases List.mem_append.mp hx with mem | last
    · obtain ⟨seen,eq,p⟩ := t.pending x mem
      have ne : x ≠ a := by rintro rfl; contradiction
      exact ⟨by simp [mark,put,ne,seen],eq,.extend p next⟩
    · obtain rfl := List.mem_singleton.mp last
      exact ⟨by simp [mark,put],old,.one next⟩
  · intro x hx
    simp only [List.mem_append,List.mem_singleton,not_or] at hx
    simpa only [Entry,mark,put,hx.2,↓reduceIte] using t.other x hx.1

theorem Trail.stop (t : Trail g base s path a)
    (stop : g a = none) : Answer g base a (s.offset a) := by
  by_cases mem : a ∈ path
  · rw [(t.pending a mem).2.1]
    exact terminal stop
  · have ok := t.other a mem
    unfold Entry at ok
    split at ok
    · rw [ok]
      exact terminal stop
    · exact (ok.1 stop).elim

theorem Trail.lookup (t : Trail g base s path a)
    (hit : s.resolved a = some result) : Answer g base a result := by
  by_cases mem : a ∈ path
  · obtain ⟨seen,_,cycle⟩ := t.pending a mem
    rw [Option.some.inj (hit.symm.trans seen)]
    intro h
    simp [no_root cycle]
  · have ok := t.other a mem
    rw [Entry,hit] at ok
    exact ok.2.1

variable {k : Nat}

theorem updates (k h x : Nat) (path : List Nat) (s : AliasState) :
    let t := path.foldl (assign k h) s
    t.resolved x = (if x ∈ path then some (some h) else s.resolved x) ∧
    t.offset x = (if x ∈ path then some h else s.offset x) := by
  induction path generalizing s with
  | nil => simp
  | cons y ys ih =>
    have step := ih (assign k h s y)
    by_cases mem : x ∈ ys
    · simpa [mem] using step
    simpa [mem,assign,put] using step

theorem Prior.source (p : Prior g a b) : g a ≠ none := by
  induction p with
  | one hit => simp [hit]
  | extend _ _ ih => exact ih

theorem Trail.apply (tr : Trail g base s path a) (k : Nat) (result : Option Nat) (x : Nat) :
    let t := finish k path s result
    t.resolved x = (if x ∈ path then some result else s.resolved x) ∧
    t.offset x = (if x ∈ path then result.or (base x) else s.offset x) := by
  cases result with
  | some h => exact updates k h x path s
  | none =>
    by_cases mem : x ∈ path
    · have h := tr.pending x mem
      simp [finish,mem,h.1,h.2.1,Option.or]
    simp [finish,mem]

theorem Trail.complete (tr : Trail g base s path a) (ans : Answer g base a result)
    (k : Nat) : Valid g base (finish k path s result) := by
  intro x
  have h := tr.apply k result x
  rw [Entry,h.1,h.2]
  by_cases mem : x ∈ path
  · have p := (tr.pending x mem).2.2
    rw [if_pos mem,if_pos mem]
    exact ⟨p.source,fun j => (ans j).trans p.same.symm,rfl⟩
  rw [if_neg mem,if_neg mem]
  exact tr.other x mem

/-- Count unvisited keys, including repeats in a covering list. -/
def fresh (s : AliasState) (keys : List Nat) :=
  (keys.filter fun k => (s.resolved k).isNone).length

theorem fresh_cons (s : AliasState) (x : Nat) (xs : List Nat) :
    fresh s (x::xs) = fresh s xs + if s.resolved x = none then 1 else 0 := by
  cases eq : s.resolved x <;> simp [fresh,eq]

theorem removed (x : Nat) (s : AliasState) (keys : List Nat) :
    fresh (mark s x) keys ≤ fresh s keys ∧
      (x ∈ keys → s.resolved x = none → fresh (mark s x) keys < fresh s keys) := by
  induction keys with
  | nil => simp [fresh]
  | cons y ys ih =>
    rw [fresh_cons,fresh_cons]
    have un := ih.1
    by_cases eq : y = x
    · subst y
      have seen : (mark s x).resolved x = some none := by simp [mark,put]
      rw [seen, if_neg (by simp)]
      constructor
      · omega
      · intro _ hit
        rw [if_pos hit]
        omega
    · have keep : (mark s x).resolved y = s.resolved y := by simp [mark,put,eq]
      rw [keep]
      refine ⟨by omega,?_⟩
      intro mem new
      have lt := ih.2 ((List.mem_cons.mp mem).resolve_left (Ne.symm eq)) new
      omega

def Done (g : Edges) (s : AliasState) (x : Nat) := g x = none ∨ s.resolved x ≠ none

def Extends (s t : AliasState) := ∀ x, s.resolved x ≠ none → t.resolved x ≠ none

theorem Trail.extends (tr : Trail g base s path a) (k : Nat) (r : Option Nat) :
    Extends s (finish k path s r) := by
  intro x known
  rw [(tr.apply k r x).1]
  split <;> simp_all

/-- The visit bound is one more than the number of fresh keys, for
    the last lookup of an absent edge or a cached entry. -/
def Covers (g : Edges) (keys : List Nat) :=
  ∀ a b, g a = some b → a ∈ keys

theorem walk_ok (cover : Covers g keys) (tr : Trail g base s path a)
    (budget : fresh s keys < n) (k : Nat) :
    ∃ t, walk g k n path s a = some t ∧ Valid g base t ∧ Extends s t ∧ Done g t a := by
  induction n generalizing s path a with
  | zero => omega
  | succ n ih =>
    rw [walk]
    cases edge : g a with
    | none =>
      exact ⟨_,rfl,tr.complete (tr.stop edge) _,tr.extends _ _,.inl edge⟩
    | some b =>
      simp only [cached,Projected.StateAlias.step]
      cases hit : s.resolved a with
      | some r =>
        have keep := tr.extends k r
        exact ⟨_,rfl,tr.complete (tr.lookup hit) _,keep,.inr (keep a (by simp [hit]))⟩
      | none =>
        have dec := (removed a s keys).2 (cover a b edge) hit
        obtain ⟨t,eq,ok,keep,_⟩ := ih (tr.push edge hit) (by omega)
        refine ⟨t,eq,ok,?_,.inr (keep a (by simp [mark,put]))⟩
        intro x hx
        apply keep
        by_cases same : x = a <;> simp [mark,put,same,hx]

def sweep (g : Edges) (n : Nat) (xs : List Nat) (s : AliasState) :=
  xs.foldl (fun out k => out.bind fun t => walk g k n [] t k) (some s)

theorem sweep_ok (cover : Covers g keys) (ok : Valid g base s) (xs : List Nat) :
    ∃ t, sweep g (keys.length+1) xs s = some t ∧ Valid g base t ∧ Extends s t ∧
      ∀ x ∈ xs, Done g t x := by
  induction xs generalizing s with
  | nil => exact ⟨s,rfl,ok,fun _ h => h,by simp⟩
  | cons x xs ih =>
    have small : fresh s keys ≤ keys.length := List.length_filter_le _ _
    obtain ⟨u,eq,good,preserve,done⟩ :=
      walk_ok cover (Trail.empty ok x) (Nat.lt_succ_of_le small) x
    obtain ⟨t,tail,last,keep,all⟩ := ih good
    refine ⟨t,?_,last,fun k seen => keep k (preserve k seen),?_⟩
    · simpa only [sweep,List.foldl_cons,Option.bind_some,eq] using tail
    · intro k mem
      rcases List.mem_cons.mp mem with rfl|inside
      · exact done.imp_right (keep k)
      exact all k inside

/-- Resolve to the original offset at the terminal key. If there is no
    such offset, including cycles and their incoming paths, keep the
    source's own offset. -/
structure Output (g : Edges) (base out : Offsets) : Prop where
  resolve : ∀ a h, Reaches g base a h → out a = some h
  keep : ∀ a, (∀ h, ¬Reaches g base a h) → out a = base a

theorem valid_output (ok : Valid g base s) (done : ∀ a, Done g s a) :
    Output g base s.offset := by
  have entries (a : Nat) : ∃ r, Answer g base a r ∧ s.offset a = r.or (base a) := by
    have entry := ok a
    cases eq : s.resolved a with
    | some r =>
      rw [Entry,eq] at entry
      exact ⟨r,entry.2⟩
    | none =>
      have stop := (done a).resolve_right (by simp [eq])
      rw [Entry,eq] at entry
      refine ⟨base a,terminal stop,?_⟩
      cases h : base a <;> simp [entry,h,Option.or]
  constructor
  · intro a h yes
    obtain ⟨r,ans,eq⟩ := entries a
    rw [eq,(ans h).mpr yes]
    rfl
  · intro a no
    obtain ⟨r,ans,eq⟩ := entries a
    cases r with
    | none => exact eq
    | some h => exact (no h ((ans h).mp rfl)).elim

theorem all_inputs (base : Offsets) (cover : Covers g keys) :
    ∃ t, Projected.StateAlias.run g base keys = some t ∧ Output g base t.offset := by
  have init : Valid g base (initial base) := fun _ => rfl
  obtain ⟨t,eq,ok,_,done⟩ := sweep_ok cover init keys
  refine ⟨t,eq,valid_output ok ?_⟩
  intro a
  cases edge : g a with
  | none => exact .inl edge
  | some b => exact done a (cover a b edge)

theorem Output.deterministic {u v : Offsets} (left : Output g base u) (right : Output g base v) :
    u = v := by
  funext a
  by_cases found : ∃ h, Reaches g base a h
  · obtain ⟨h,reach⟩ := found
    exact (left.resolve a h reach).trans (right.resolve a h reach).symm
  have no := not_exists.mp found
  exact (left.keep a no).trans (right.keep a no).symm

/-- Different enumerations, even with duplicates or additional keys,
    produce the same stable offsets. -/
theorem order_independent (base : Offsets) {xs ys : List Nat}
    (left : Covers g xs) (right : Covers g ys) :
    (Projected.StateAlias.run g base xs).map (·.offset) =
      (Projected.StateAlias.run g base ys).map (·.offset) := by
  obtain ⟨u,hu,first⟩ := all_inputs base left
  obtain ⟨v,hv,last⟩ := all_inputs base right
  rw [hu,hv,Option.map_some,Option.map_some,first.deterministic last]

theorem sharing {out : Offsets} (ok : Output g base out)
    (edge : g a = some b) (placed : Reaches g base b h) :
    out a = out b := by
  rw [ok.resolve b h placed,ok.resolve a h ((follow edge).mpr placed)]

theorem cycle {out : Offsets} (ok : Output g base out) (back : Prior g a a) :
    out a = base a :=
  ok.keep a (fun _ => no_root back)

def Endpoint (g : Edges) (a r : Nat) :=
  g r = none ∧ (a = r ∨ Prior g a r)

theorem Prior.prepend (edge : g a = some b) (p : Prior g b c) : Prior g a c := by
  induction p with
  | one hit => exact .extend (.one edge) hit
  | extend _ hit ih => exact .extend ih hit

theorem endpoint (reach : Reaches g base a h) :
    ∃ r, base r = some h ∧ Endpoint g a r := by
  obtain ⟨_,home⟩ := reach
  induction home with
  | last stop placed => exact ⟨_,placed,stop,.inl rfl⟩
  | more edge _ ih =>
    obtain ⟨r,offset,stop,eq|p⟩ := ih
    · exact ⟨r,offset,stop,.inr (.one (eq ▸ edge))⟩
    exact ⟨r,offset,stop,.inr (p.prepend edge)⟩

theorem owner {out : Offsets} (ok : Output g base out) (atHome : out a = some h) :
    ∃ r, base r = some h ∧ (a = r ∨ Endpoint g a r) := by
  by_cases someHome : ∃ k, Reaches g base a k
  · obtain ⟨k,reach⟩ := someHome
    obtain rfl := Option.some.inj ((ok.resolve a k reach).symm.trans atHome)
    obtain ⟨r,offset,done⟩ := endpoint reach
    exact ⟨r,offset,.inr done⟩
  rw [ok.keep a (not_exists.mp someHome)] at atHome
  exact ⟨a,atHome,.inl rfl⟩

/-- Two branches cannot accidentally share a discarded intermediate
    slot. This statement assumes distinct original stable homes. -/
theorem no_accidental_sharing {out : Offsets} (ok : Output g base out)
    (separate : ∀ x y k, base x = some k → base y = some k → x = y)
    (diff : a ≠ b) (left : out a = some h) (right : out b = some h) :
    ∃ r, base r = some h ∧ Endpoint g a r ∧ Endpoint g b r := by
  obtain ⟨r,hr,lp⟩ := owner ok left
  obtain ⟨t,ht,rp⟩ := owner ok right
  obtain rfl := separate r t h hr ht
  refine ⟨r,hr,?_⟩
  rcases lp with rfl|p <;> rcases rp with eq|q
  · exact (diff eq.symm).elim
  · exact ⟨⟨q.1,.inl rfl⟩,q⟩
  · exact ⟨p,p.1,.inl eq⟩
  exact ⟨p,q⟩

#print axioms unique
#print axioms follow
#print axioms Prior.same
#print axioms Prior.longer
#print axioms no_root
#print axioms terminal
#print axioms Trail.empty
#print axioms Trail.push
#print axioms Trail.stop
#print axioms Trail.lookup
#print axioms updates
#print axioms Prior.source
#print axioms Trail.apply
#print axioms Trail.complete
#print axioms fresh_cons
#print axioms removed
#print axioms Trail.extends
#print axioms walk_ok
#print axioms sweep_ok
#print axioms valid_output
#print axioms all_inputs
#print axioms Output.deterministic
#print axioms order_independent
#print axioms sharing
#print axioms cycle
#print axioms Prior.prepend
#print axioms endpoint
#print axioms owner
#print axioms no_accidental_sharing
end Optimizer.Sir.StateAlias
