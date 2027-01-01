import SirBranchFacts
import SirGvn
import SirRedirect
import SirSccp

/- Speculation in if-conversion. Preserve the order of all stores and
   of all other instructions, moving stores past independent assignments. -/
namespace Optimizer.Sir.Execution.Diamond
open Dce SSA Schedule
variable {w : Nat → Nat} {xs ys : Code w} {i : Instruction w}
  {four : Bool} {sg : Nat → Bool}

def compute (xs : Code w) := xs.filter fun i => !isStore i
def stores (xs : Code w) := xs.filter isStore

structure Simple (xs : Code w) : Prop where
  moves : ∀ i ∈ xs, movable i
  away : ∀ i ∈ stores xs, ∀ j ∈ compute xs, memory i j

theorem Simple.tail (h : Simple (i :: xs)) : Simple xs :=
  ⟨fun _ m => h.moves _ (List.mem_cons_of_mem _ m), fun _ a _ b =>
    h.away _ (List.mem_filter.mpr ⟨List.mem_cons_of_mem _ (List.mem_filter.mp a).1,
      (List.mem_filter.mp a).2⟩) _
      (List.mem_filter.mpr ⟨List.mem_cons_of_mem _ (List.mem_filter.mp b).1,
      (List.mem_filter.mp b).2⟩)⟩

theorem Simple.assign (h : Simple xs) (m : i ∈ compute xs) : ∃ d, Assignment i d := by
  obtain ⟨mem, keep⟩ := List.mem_filter.mp m
  cases shape (h.moves _ mem) with
  | store => contradiction
  | assign a => exact ⟨_, a⟩

private theorem slide (ok : ∀ j ∈ ys, independent i j) :
    Change four sg (i :: (ys ++ xs)) (ys ++ i :: xs) := by
  induction ys with
  | nil => exact .refl _
  | cons j ys ih =>
    exact ((exchange (ok j List.mem_cons_self)).append (ys ++ xs)).trans
      ((ih fun _ m => ok _ (List.mem_cons_of_mem _ m)).cons j)

theorem Simple.postpone (h : Simple xs) (order : xs.Pairwise Before) :
    Change four sg xs (compute xs ++ stores xs) := by
  induction xs with
  | nil => exact .refl _
  | cons i xs ih =>
    obtain ⟨prev, rest⟩ := List.pairwise_cons.mp order
    have first := (ih h.tail rest).cons i
    cases keep : isStore i with
    | false => simpa [compute, stores, keep] using first
    | true =>
      have hit : i ∈ stores (i :: xs) := List.mem_filter.mpr ⟨List.mem_cons_self, keep⟩
      have ok : ∀ j ∈ compute xs, independent i j := by
        intro j m
        have mem := (List.mem_filter.mp m).1
        have dis := h.away i hit j (List.mem_filter.mpr
          ⟨List.mem_cons_of_mem _ mem, (List.mem_filter.mp m).2⟩)
        apply can_exchange (prev j mem)
        have mov := h.moves _ List.mem_cons_self
        have mov' := h.tail.moves j mem
        have back : memory j i := by
          have notStore := (List.mem_filter.mp m).2
          cases j <;> first | rfl | contradiction
        simp only [readyAfter, mov, mov', dis, back, Bool.and_true, Bool.true_and]
        cases i <;> first | contradiction | rfl
      simpa [compute, stores, keep] using first.trans (slide ok)

theorem filter_written : written (compute xs) = written xs := by
  induction xs with
  | nil => rfl
  | cons i xs ih =>
    simp only [compute, written] at *
    cases m : isStore i with
    | false => simp only [List.filter_cons, m, Bool.not_false, ↓reduceIte, List.filterMap_cons, ih]
    | true =>
      have dst : (info i).dst = none := by cases i <;> first | rfl | contradiction
      simp only [List.filter_cons, m, Bool.not_true, Bool.false_eq_true, ↓reduceIte,
        List.filterMap_cons, dst, ih]

#print axioms Simple.postpone
#print axioms Simple.assign
#print axioms filter_written
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce Schedule
variable {w : Nat → Nat} {xs ys : Code w} {k : Terminator}
  {a : SSA.Set} {four : Bool} {sg : Nat → Bool} {s t : Frame w}

theorem compute_defined (h : defined k xs a) : defined k (compute xs) a := by
  induction xs generalizing a with
  | nil => exact h
  | cons i xs ih =>
    cases m : isStore i with
    | false =>
      have eq : compute (i :: xs) = i :: compute xs := by simp [compute, m]
      rw [eq]
      exact ⟨h.1, ih h.2⟩
    | true =>
      have eq : compute (i :: xs) = compute xs := by simp [compute, m]
      have dst : (info i).dst = none := by cases i <;> first | rfl | contradiction
      rw [eq]
      exact ih (h.2.extend fun _ r => r.resolve_right (by simp [dst]))

theorem speculative (h : ∀ i ∈ xs, ∃ d, Assignment i d) (four : Bool) (sg : Nat → Bool)
    (s : Frame w) : ∃ v, body four sg xs s = ([], v, none) ∧ v.world = s.world ∧
      ∀ r ∉ written xs, v.regs r = s.regs r := by
  induction xs generalizing s with
  | nil => exact ⟨_, rfl, rfl, fun _ _ => rfl⟩
  | cons i xs ih =>
    obtain ⟨d, assignment⟩ := h i List.mem_cons_self
    obtain ⟨v, run, world, regs⟩ := ih (fun _ m => h _ (List.mem_cons_of_mem _ m))
      (write id s d ((execute four sg i s).2.1.regs d))
    refine ⟨v, ?_, world, ?_⟩
    · rw [body, assignment.one four sg s]
      simp only [run, List.nil_append]
    intro r fresh
    simp only [written, List.filterMap_cons, assignment.dst, List.mem_cons, not_or] at fresh
    rw [regs _ fresh.2]
    simp [write, Ne.symm fresh.1]

theorem Simple.run (h : Simple xs) (four : Bool) (sg : Nat → Bool) (s : Frame w) :
    ∃ t, body four sg (compute xs) s = ([], t, none) ∧ t.world = s.world ∧
      ∀ r ∉ written xs, t.regs r = s.regs r := by
  simpa only [filter_written] using speculative (fun _ m => h.assign m) four sg s

theorem Simple.chosen (h : Simple xs) (ok : defined k xs a) (link : FrameLink a s t)
    (four : Bool) (sg : Nat → Bool) :
    ∃ l r, body four sg (compute xs) s = ([], l, none) ∧
      body four sg (compute xs) t = ([], r, none) ∧ FrameLink (after a xs) l r := by
  have agree := link.same_body (compute_defined ok)
    (fun _ m => (h.assign m).choose_spec.explicit) four sg
  obtain ⟨l, hl, _⟩ := h.run four sg s
  obtain ⟨r, hr, _⟩ := h.run four sg t
  simp only [hl, hr] at agree
  have link' := agree.2.2.2 trivial
  unfold after at link'
  rw [filter_written] at link'
  exact ⟨l, r, hl, hr, link'⟩

def pick {α : Type} (flag : Bool) (x y : α) := if flag then x else y

structure Pair (a : SSA.Set) (xs ys : Code w) : Prop where
  left : Simple xs
  right : Simple ys
  freshLeft : ∀ r ∈ written xs, ¬a r
  freshRight : ∀ r ∈ written ys, ¬a r
  disjoint : ∀ r ∈ written xs, r ∉ written ys

theorem Pair.speculate (h : Pair a xs ys) (flag : Bool) (ok : defined k (pick flag xs ys) a)
    (link : FrameLink a s t) (four : Bool) (sg : Nat → Bool) :
    ∃ l r, body four sg (compute (pick flag xs ys)) s = ([], l, none) ∧
      body four sg (compute xs ++ compute ys) t = ([], r, none) ∧
      FrameLink (after a (pick flag xs ys)) l r ∧ ∀ x, a x → l.regs x = s.regs x := by
  cases flag with
  | false =>
    obtain ⟨v, run, world, keep⟩ := h.left.run four sg t
    have mid : FrameLink a s v := ⟨link.world.trans world.symm, fun x m =>
      (link.regs x m).trans (keep x fun hit => h.freshLeft x hit m).symm⟩
    obtain ⟨l, r, first, second, post⟩ := h.right.chosen (show defined k ys a from ok) mid four sg
    refine ⟨l,r, first, ?_, post, ?_⟩
    · simp [body_append, run, second]
    obtain ⟨_, eq, _, rest⟩ := h.right.run four sg s
    rw [first] at eq
    cases eq
    exact fun x m => rest x fun hit => h.freshRight x hit m
  | true =>
    obtain ⟨l, v, first, second, post⟩ := h.left.chosen (show defined k xs a from ok) link four sg
    obtain ⟨r, run, world, keep⟩ := h.right.run four sg v
    refine ⟨l,r, first, ?_, ⟨post.world.trans world.symm, ?_⟩, ?_⟩
    · simp [body_append, second, run]
    · intro x m
      refine (post.regs x m).trans (keep x ?_).symm
      exact m.elim (fun old hit => h.freshRight x hit old) (h.disjoint x)
    obtain ⟨_, eq, _, rest⟩ := h.left.run four sg s
    rw [first] at eq
    cases eq
    exact fun x m => rest x fun hit => h.freshLeft x hit m

#print axioms compute_defined
#print axioms Simple.run
#print axioms Pair.speculate
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce Predicate

/-- One pair of jump arguments or stored values. Equal sources need no
    instruction unless merging the join defines a new parameter here. -/
structure Choice (w : Nat → Nat) where
  yes : Nat
  no : Nat
  out : Nat
  hy : w yes = w out
  hn : w no = w out

namespace Choice
variable {w : Nat → Nat} {s : Frame w} {c : Nat} {flag : Bool} (x : Choice w)

def src (flag : Bool) := pick flag x.yes x.no

def emit (c : Nat) : Code w :=
  if x.yes = x.no then
    if x.out = x.yes then [] else [.localOp (.ident x.out x.yes)]
  else [.localOp (.mux x.out c x.yes x.no x.hy x.hn)]

theorem fit (flag : Bool) : w (x.src flag) = w x.out := by
  cases flag
  · exact x.hn
  · exact x.hy

theorem delivers (test : Matches flag (s.regs c)) (four : Bool) (sg : Nat → Bool) :
    ∃ t, body four sg (x.emit c) s = ([], t, none) ∧
      t.world = s.world ∧ val t x.out = val s (x.src flag) ∧
      ∀ r ∉ written (x.emit c), t.regs r = s.regs r := by
  obtain ⟨y,n,d,hy,hn⟩ := x
  have value (z : Nat) (h : w z = w d) :
      val (write id s d (h ▸ s.regs z)) d = val s z := by
    simp only [val, write, ↓reduceDIte]
    generalize s.regs z = word
    generalize w z = a at *
    cases h
    rfl
  by_cases same : y = n
  · subst n
    by_cases reuse : d = y
    · subst d
      exact ⟨s, by simp [emit, body], rfl, by simp [src, pick], fun _ _ => rfl⟩
    · refine ⟨write id s d (hy ▸ s.regs y), ?_, rfl, ?_, ?_⟩
      · simp only [emit, ↓reduceIte, reuse, body, execute, Sir.step, cast_same hy]
        rfl
      · simpa only [src, pick, ite_self] using value y hy
      · simp [emit, reuse, written, info, pureDef, write]
        grind
  · refine ⟨write id s d ((show w (pick flag y n) = w d from
        fit ⟨y,n,d,hy,hn⟩ flag) ▸ s.regs (pick flag y n)), ?_, rfl, value _ _, ?_⟩
    · cases flag <;> simp [emit, same, body, execute, Sir.step, test.select, pick]
    · simp [emit, same, written, info, pureDef, write]
      grind

end Choice

#print axioms Choice.fit
#print axioms Choice.delivers
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Predicate
variable {w : Nat → Nat} {s t : Frame w} {c : Nat} {flag : Bool} {a : SSA.Set}
  {xs : List (Choice w)}

def srcs (flag : Bool) (xs : List (Choice w)) := xs.map fun x => x.src flag
def outs (xs : List (Choice w)) := xs.map Choice.out
def selectAll (c : Nat) (xs : List (Choice w)) := xs.flatMap fun x => x.emit c

/-- Later assignments never overwrite a delivered argument. The source
    set contains the condition and the inputs of the chosen arm. -/
structure Distinct (c : Nat) (a : SSA.Set) (xs : List (Choice w)) : Prop where
  fresh : ∀ r ∈ written (selectAll c xs), ¬a r
  later : xs.Pairwise fun x y => x.out ∉ written (y.emit c)

theorem Distinct.deliver (h : Distinct c a xs)
    (inputs : ∀ x ∈ xs, a (x.src flag)) (hc : a c) (test : Matches flag (t.regs c))
    (four : Bool) (sg : Nat → Bool) :
    ∃ v, body four sg (selectAll c xs) t = ([], v, none) ∧
      v.world = t.world ∧ (∀ x ∈ xs, val v x.out = val t (x.src flag)) ∧
      ∀ r ∉ written (selectAll c xs), v.regs r = t.regs r := by
  induction xs generalizing t with
  | nil => exact ⟨t,rfl,rfl,by simp,fun _ _ => rfl⟩
  | cons x xs ih =>
    have split : written (selectAll c (x::xs)) =
        written (x.emit c) ++ written (selectAll c xs) := by
      simp only [written, selectAll, List.flatMap_cons, List.filterMap_append]
    have fresh := h.fresh
    rw [split] at fresh
    obtain ⟨later, rest⟩ := List.pairwise_cons.mp h.later
    obtain ⟨m, first, world, out, keep⟩ := x.delivers test four sg
    have old (r) (hr : a r) := keep r fun hit => fresh r (List.mem_append_left _ hit) hr
    obtain ⟨v, tail, wv, args, left⟩ :=
      ih ⟨fun r hit => fresh r (List.mem_append_right _ hit), rest⟩
        (fun _ mem => inputs _ (List.mem_cons_of_mem _ mem)) (t := m) (by rw [old c hc]; exact test)
    have unseen : x.out ∉ written (selectAll c xs) := by
      simp only [written, selectAll, List.filterMap_flatMap, List.mem_flatMap]
      exact fun ⟨y, h, mem⟩ => later y h mem
    refine ⟨v, ?_, wv.trans world, ?_, ?_⟩
    · change body four sg (x.emit c ++ selectAll c xs) t = _
      simp [body_append, first, tail]
    · intro y mem
      rcases List.mem_cons.mp mem with rfl | hit
      · exact (congrArg (Value.mk _) (left _ unseen)).trans out
      · exact (args y hit).trans (congrArg (Value.mk _) (old _ (inputs y mem)))
    · rw [split]
      intro r m
      obtain ⟨p,q⟩ := not_or.mp (mt List.mem_append.mpr m)
      exact (left r q).trans (keep r p)

theorem arguments (h : Distinct c a xs) (link : FrameLink a s t)
    (inputs : ∀ x ∈ xs, a (x.src flag)) (hc : a c) (test : Matches flag (s.regs c))
    (four : Bool) (sg : Nat → Bool) :
    ∃ v, body four sg (selectAll c xs) t = ([], v, none) ∧ FrameLink a s v ∧
      (outs xs).map (val v) = (srcs flag xs).map (val s) := by
  obtain ⟨v, run, world, args, regs⟩ := h.deliver inputs hc (by rw [← link.regs _ hc]; exact test)
    four sg
  refine ⟨v, run, ⟨link.world.trans world.symm,
    fun r m => (link.regs _ m).trans (regs r fun hit => h.fresh r hit m).symm⟩, ?_⟩
  simp only [outs, srcs, List.map_map, Function.comp_def]
  apply List.map_congr_left
  intro x m
  exact (args x m).trans (congrArg (Value.mk _) (link.regs _ (inputs x m)).symm)

#print axioms Distinct.deliver
#print axioms arguments
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Predicate

/-- The two arms have exactly this list of destinations, in this order.
    A pair can write only the low portion of its inputs. -/
structure Deposit (w : Nat → Nat) where
  addr : Nat
  offset : Nat
  bits : Nat
  pair : Choice w
  fit : bits ≤ w pair.out

variable {w : Nat → Nat} {s t : Frame w} {c : Nat} {flag : Bool} {a : SSA.Set}
  {ds : List (Deposit w)} {keep : List Nat}

def Deposit.src (d : Deposit w) (flag : Bool) : Instruction w :=
  .store d.addr d.offset d.bits (d.pair.src flag) (by rw [d.pair.fit]; exact d.fit)

def Deposit.emit (d : Deposit w) (c : Nat) : Code w :=
  d.pair.emit c ++ [.store d.addr d.offset d.bits d.pair.out d.fit]

def before (flag : Bool) (ds : List (Deposit w)) := ds.map fun d => d.src flag
def publish (c : Nat) (ds : List (Deposit w)) := ds.flatMap fun d => d.emit c

def Scratch (c : Nat) (a : SSA.Set) (keep : List Nat) (ds : List (Deposit w)) :=
  ∀ d ∈ ds, ∀ r ∈ written (d.pair.emit c), ¬a r ∧ r ∉ keep

theorem publish_sound (h : Scratch c a keep ds) (link : FrameLink a s t)
    (inputs : ∀ d ∈ ds, a (d.pair.src flag)) (hc : a c) (test : Matches flag (s.regs c))
    (four : Bool) (sg : Nat → Bool) :
    ∃ l r, body four sg (before flag ds) s = ([], l, none) ∧
      body four sg (publish c ds) t = ([], r, none) ∧ FrameLink a l r ∧
      l.regs = s.regs ∧ keep.map (val r) = keep.map (val t) := by
  induction ds generalizing s t with
  | nil => exact ⟨_,_,rfl,rfl,link,rfl,rfl⟩
  | cons d ds ih =>
    obtain ⟨v, run, world, value, kept⟩ := d.pair.delivers
      (s := t) (c := c) (flag := flag) (by rw [← link.regs _ hc]; exact test) four sg
    have same : val v d.pair.out = val s (d.pair.src flag) :=
      value.trans (congrArg (Value.mk _) (link.regs _ (inputs d List.mem_cons_self)).symm)
    have data : unpack (v.regs d.pair.out) = unpack (s.regs (d.pair.src flag)) :=
      Subst.value_congr (fun z => unpack z) same
    let m := store s.world d.addr d.offset d.bits (unpack (s.regs (d.pair.src flag)))
    have mid : FrameLink a { s with world := m } { v with world := m } := by
      refine ⟨rfl, fun x mx => (link.regs _ mx).trans (kept x ?_).symm⟩
      exact fun hit => (h d List.mem_cons_self x hit).1 mx
    obtain ⟨l,r,left,right,post,regs,args⟩ := ih
      (fun _ mem => h _ (List.mem_cons_of_mem _ mem)) mid
      (fun _ mem => inputs _ (List.mem_cons_of_mem _ mem)) test
    unfold m at left right
    refine ⟨l,r, ?_, ?_, post, regs, args.trans ?_⟩
    · change body four sg (d.src flag :: before flag ds) s = _
      simp only [body, Deposit.src, execute, left, List.nil_append]
    · change body four sg ((d.pair.emit c ++ [_]) ++ publish c ds) t = _
      rw [List.append_assoc, body_append, run]
      simp only [List.singleton_append, body, execute, world, ← link.world, data, right,
        List.nil_append]
    · apply List.map_congr_left
      intro x mem
      exact congrArg (Value.mk _) (kept x fun hit => (h d List.mem_cons_self x hit).2 mem)

#print axioms publish_sound
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce Predicate Schedule
variable {w : Nat → Nat} {s t : Frame w} {flag : Bool} {base : SSA.Set}
  {xs : Code w} {ds : List (Deposit w)} {k : Terminator}

theorem stored_input (ok : Simple xs) (reads : defined k xs base)
    (shape : stores xs = before flag ds) :
    ∀ d ∈ ds, after base xs (d.pair.src flag) := by
  intro d md
  have mem : d.src flag ∈ stores xs := by rw [shape]; exact List.mem_map_of_mem md
  have m := (List.mem_filter.mp mem).1
  exact reads.input m (by rw [declared (ok.moves _ m)]; exact List.mem_cons_self)

structure Body (w : Nat → Nat) where
  cond : Nat
  yes : Code w
  no : Code w
  args : List (Choice w)
  writes : List (Deposit w)

namespace Body
variable {p : Body w}

def arm (p : Body w) (flag : Bool) := pick flag p.yes p.no

def emit (p : Body w) :=
  (compute p.yes ++ compute p.no) ++ selectAll p.cond p.args ++ publish p.cond p.writes

structure Ready (p : Body w) (base : SSA.Set) : Prop where
  arms : Pair base p.yes p.no
  control : base p.cond
  values : ∀ f, Distinct p.cond (after base (p.arm f)) p.args
  dest : ∀ f, stores (p.arm f) = before f p.writes
  temps : ∀ f, Scratch p.cond (after base (p.arm f)) (outs p.args) p.writes

theorem Ready.sound (h : p.Ready base) (link : FrameLink base s t)
    (test : Matches flag (s.regs p.cond)) (ok : defined k (p.arm flag) base)
    (args : ∀ x ∈ p.args, after base (p.arm flag) (x.src flag))
    (order : (p.arm flag).Pairwise Before) (four : Bool) (sg : Nat → Bool) :
    ∃ l r, body four sg (p.arm flag) s = ([], l, none) ∧
      body four sg p.emit t = ([], r, none) ∧ FrameLink (after base (p.arm flag)) l r ∧
      (outs p.args).map (val r) = (srcs flag p.args).map (val l) := by
  have easy : Simple (p.arm flag) := by
    cases flag
    · exact h.arms.right
    · exact h.arms.left
  obtain ⟨v,z,left,right,mid,kept⟩ := h.arms.speculate flag ok link four sg
  have truth : Matches flag (v.regs p.cond) := by rw [kept _ h.control]; exact test
  obtain ⟨m, select, post, values⟩ :=
    arguments (h.values flag) mid args (.inl h.control) truth four sg
  obtain ⟨l,r,q,u,endLink,regs,still⟩ :=
    publish_sound (h.temps flag) post (stored_input easy ok (h.dest flag))
      (.inl h.control) truth four sg
  refine ⟨l,r,?_,?_,endLink,still.trans (values.trans ?_)⟩
  · change body four sg (compute (p.arm flag)) s = _ at left
    rw [(easy.postpone (four := four) (sg := sg) order).same s]
    simp [body_append, left, h.dest, q]
  · rw [emit, body_append, body_append, right]
    simp [select, u]
  · exact List.map_congr_left fun _ _ => congrArg (Value.mk _) (congrFun regs _).symm

#print axioms stored_input
#print axioms Ready.sound
end Body
end Optimizer.Sir.Execution.Diamond

/- Parameter passing at the boundary of a changed region compares
   values including their widths. Sources use the old snapshot. -/
namespace Optimizer.Sir.Execution
open SSA
variable {w : Nat → Nat} {s t l r : Frame w} {ps xs ys : List Nat} {a : SSA.Set}

theorem FrameLink.transfer (link : FrameLink a l r) (fit : ps.map w = xs.map w)
    (same : xs.map (val s) = ys.map (val t)) :
    ∃ u v, Execution.transfer s ps xs l = some u ∧ Execution.transfer t ps ys r = some v ∧
      FrameLink (fun x => x ∈ ps ∨ a x) u v := by
  induction ps generalizing xs ys l r a with
  | nil =>
    cases xs with
    | cons => contradiction
    | nil =>
      cases ys with
      | cons => contradiction
      | nil => exact ⟨_,_,rfl,rfl,link.sub fun _ m => m.resolve_left (by simp)⟩
  | cons p ps ih =>
    cases xs with
    | nil => contradiction
    | cons x xs =>
      cases ys with
      | nil => contradiction
      | cons y ys =>
        obtain ⟨hw, tail⟩ := List.cons.inj fit
        obtain ⟨eq, rest⟩ := List.cons.inj same
        have hy : w y = w p := (congrArg Value.width eq).symm.trans hw.symm
        simp only [Execution.transfer, hw.symm, hy, ↓reduceDIte, Subst.cast_congr hy hw.symm eq.symm]
        obtain ⟨u,v,first,second,post⟩ :=
          ih (link.assign p (hw.symm ▸ s.regs x)) tail rest
        refine ⟨_,_, first,second, post.sub ?_⟩
        rintro z (m | old)
        · rcases List.mem_cons.mp m with rfl | prev
          · exact .inr (.inr rfl)
          · exact .inl prev
        · exact .inr (.inl old)

theorem transfer_self (s : Frame w) (ps : List Nat) : transfer s ps ps s = some s := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    have put : write id s p (s.regs p) = s := by
      have same : (fun r => if h : p = r then h ▸ s.regs p else s.regs r) = s.regs := by
        funext r
        split
        · subst r; rfl
        · rfl
      simp [write, same]
    simp only [transfer, ↓reduceDIte, put, ih]

theorem widths_equal (same : xs.map (val s) = ys.map (val t)) : xs.map w = ys.map w := by
  simpa only [List.map_map, Function.comp_def, val] using congrArg (List.map Value.width) same

#print axioms FrameLink.transfer
#print axioms transfer_self
#print axioms widths_equal
end Optimizer.Sir.Execution
