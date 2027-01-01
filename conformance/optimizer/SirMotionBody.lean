import SirJoin

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

theorem assignment (h : (info i).effects = false) : ∃ d, Assignment i d := by
  have mov : movable i := by
    cases i with
    | observedStore _ _ n => cases n <;> contradiction
    | effect dst => cases dst <;> contradiction
    | store | commit => contradiction
    | _ => simp [movable,h,Projected.barrier_eq]
  cases shape mov with
  | assign proof => exact ⟨_,proof⟩
  | store => contradiction

def RegisterOnly (four : Bool) (sg : Nat → Bool) (i : Instruction w) :=
  ∀ d, (info i).dst = some d → ∀ s t, (∀ r ∈ required i, s.regs r = t.regs r) →
    (execute four sg i s).2.1.regs d = (execute four sg i t).2.1.regs d

theorem equal_result (pure : (info i).effects = false)
    (independent : s.world = t.world ∨ RegisterOnly four sg i)
    (inputs : ∀ r ∈ required i, s.regs r = t.regs r) (dst : (info i).dst = some d) :
    (execute four sg i s).2.1.regs d = (execute four sg i t).2.1.regs d := by
  rcases independent with eq | noMem
  · have link : FrameLink (fun r => r ∈ required i) s t := ⟨eq,inputs⟩
    obtain ⟨_,assign⟩ := assignment pure
    exact (link.step (fun _ => id) assign.explicit four sg).2.2.regs _ (.inr dst)
  · exact noMem d dst _ _ inputs

theorem typed (m : Sccp.Mode) (e : Expr) (fit : e.Fits w d) :
    RegisterOnly m.four m.signed (Line.inst m (.expr d e fit)) := by
  intro r dst s t inputs
  have hr := (Line.expr_dst m d e fit).symm.trans dst
  cases Option.some.inj hr
  change ∀ r ∈ required (e.row _ m d fit).src, s.regs r = t.regs r at inputs
  rw [Expr.operands_eq] at inputs
  simp only [Line.inst,Line.row,Expr.execute_eq,write,↓reduceDIte]
  exact e.eval_same _ _ _ _ inputs

theorem typed_lookup {u : FiniteUnit} (l : Layout u four) (h : Valid u)
    {i : Instruction u.code.width} (mem : i ∈ instructions u) (dst : (info i).dst = some d)
    (hit : (Join.lookup l d).isSome) : RegisterOnly four u.code.signed i := by
  obtain ⟨e,eq⟩ := Option.isSome_iff_exists.mp hit
  obtain ⟨row,hr,found⟩ := Layout.found_some eq
  cases row with
  | other => contradiction
  | expr j g fit =>
    simp at found
    obtain ⟨rfl,rfl⟩ := found
    have nd : (written (instructions u)).Nodup := by
      rw [Copies.written_unit]
      exact (List.nodup_append.mp h.unique).2.1
    have same := unique_destination nd mem (Layout.member hr) dst (Line.expr_dst ..)
    subst i
    exact typed l.config _ fit

#print axioms assignment
#print axioms equal_result
#print axioms typed
#print axioms typed_lookup
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

/-- The computation moved to one predecessor, selected by its outputs.
    Inputs can be read before entering the original block. -/
structure Slice where
  take : Nat → Bool
  input : SSA.Set

namespace Slice
variable {p : Slice} {dirty : Bool}

def move (p : Slice) (i : Instruction w) := (info i).dst.any p.take
def code (p : Slice) (xs : Code w) := xs.filter p.move
def relevant (p : Slice) : SSA.Set := fun r => p.take r ∨ p.input r

structure Legal (p : Slice) (four : Bool) (sg : Nat → Bool) (dirty : Bool)
    (i : Instruction w) : Prop where
  explicit : (info i).readsAll = false
  away : ∀ r, (info i).dst = some r → ¬p.input r
  pure : p.move i → (info i).effects = false
  reads : p.move i → dirty → RegisterOnly four sg i
  closed : p.move i → ∀ r ∈ required i, p.relevant r

def OK (p : Slice) (four : Bool) (sg : Nat → Bool) : Bool → Code w → Prop
  | _, [] => True
  | b, i::xs => p.Legal four sg b i ∧ p.OK four sg (b || (info i).effects) xs

theorem move_iff : p.move i ↔ ∃ r, (info i).dst = some r ∧ p.take r := by
  simp [move,Option.any_eq_true]

theorem code_written : r ∈ written (p.code xs) ↔ r ∈ written xs ∧ p.take r := by
  constructor
  · intro h
    obtain ⟨i,hi,hit⟩ := List.mem_filterMap.mp h
    obtain ⟨m,sel⟩ := List.mem_filter.mp hi
    exact ⟨List.mem_filterMap.mpr ⟨_,m,hit⟩,by simpa [move,hit] using sel⟩
  · rintro ⟨mem,take⟩
    obtain ⟨i,m,dst⟩ := List.mem_filterMap.mp mem
    exact List.mem_filterMap.mpr ⟨i,List.mem_filter.mpr ⟨m,move_iff.mpr ⟨_,dst,take⟩⟩,dst⟩

theorem OK.prefix (h : p.OK four sg dirty (xs ++ ys)) : p.OK four sg dirty xs := by
  induction xs generalizing dirty with
  | nil => trivial
  | cons i xs ih => exact ⟨h.1, ih h.2⟩

theorem OK.assign (h : p.OK four sg dirty xs) (m : i ∈ p.code xs) : ∃ d, Assignment i d := by
  obtain ⟨mem,sel⟩ := List.mem_filter.mp m
  induction xs generalizing dirty with
  | nil => contradiction
  | cons j xs ih =>
    rcases List.mem_cons.mp mem with rfl | tail
    · exact assignment (h.1.pure sel)
    · exact ih h.2 (List.mem_filter.mpr ⟨tail,sel⟩) tail

theorem OK.executes (h : p.OK four sg dirty xs) (s : Frame w) :
    ∃ t, body four sg (p.code xs) s = ([],t,none) ∧ t.world = s.world ∧
      ∀ r ∉ written (p.code xs), t.regs r = s.regs r :=
  Diamond.speculative (fun _ m => h.assign m) four sg s

theorem OK.operands (h : p.OK four sg dirty xs) (m : i ∈ p.code xs) (read : r ∈ required i) :
    p.relevant r := by
  obtain ⟨mem,sel⟩ := List.mem_filter.mp m
  induction xs generalizing dirty with
  | nil => contradiction
  | cons j xs ih =>
    rcases List.mem_cons.mp mem with rfl | tail
    · exact h.1.closed sel r read
    · exact ih h.2 (List.mem_filter.mpr ⟨tail,sel⟩) tail
end Slice

#print axioms Slice.move_iff
#print axioms Slice.code_written
#print axioms Slice.OK.prefix
#print axioms Slice.OK.assign
#print axioms Slice.OK.executes
#print axioms Slice.OK.operands
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

namespace Slice
variable {p : Slice} {dirty : Bool}

structure Same (p : Slice) (dirty : Bool) (a : SSA.Set) (s t : Frame w) : Prop where
  world : ¬dirty → s.world = t.world
  agree : ∀ r, a r → p.relevant r → s.regs r = t.regs r

theorem Same.start (p : Slice) (away : ∀ r, a r → ¬p.take r)
    (world : s.world = t.world) (inputs : ∀ r, p.input r → s.regs r = t.regs r) :
    p.Same false a s t :=
  ⟨fun _ => world,fun r ready ok => inputs r (ok.resolve_left (away _ ready))⟩

theorem Same.skip (ok : p.Legal four sg dirty i) (same : p.Same dirty a s t)
    (stay : ¬ p.move i) :
    p.Same (dirty || (info i).effects) (afterDef a i) (execute four sg i s).2.1 t := by
  constructor
  · intro clean
    simp at clean
    obtain ⟨_,h⟩ := assignment clean.2
    rw [h.one]
    exact same.world (by simp [clean.1])
  intro r ready need
  have ne : (info i).dst ≠ some r := fun dst => stay
    (move_iff.mpr ⟨_,dst, need.resolve_right (ok.away _ dst)⟩)
  exact (Layout.same_reg (keeps four sg s i ok.explicit ne)).trans
    (same.agree _ (ready.resolve_right ne) need)

theorem Same.step (ok : p.Legal four sg dirty i) (same : p.Same dirty a s t)
    (move : p.move i) (use : ∀ r ∈ required i, a r) :
    let l := execute four sg i s
    let r := execute four sg i t
    r.2.2 = none ∧ p.Same (dirty || (info i).effects) (afterDef a i) l.2.1 r.2.1 := by
  obtain ⟨d,h⟩ := assignment (ok.pure move)
  have worlds : s.world = t.world ∨ RegisterOnly four sg i := by
    by_cases changed : dirty
    · exact .inr (ok.reads move changed)
    · exact .inl (same.world changed)
  have eq := equal_result h.pure worlds (fun r m => same.agree r (use r m) (ok.closed move r m)) h.dst
  refine ⟨by rw [h.one],?_,?_⟩
  · intro clean
    rw [h.one,h.one four sg t]
    exact same.world (fun yes => clean (by simp [yes]))
  intro r ready needed
  by_cases e : r = d
  · subst r; exact eq
  have ne : (info i).dst ≠ some r := by simp [h.dst,Ne.symm e]
  rw [Layout.same_reg (keeps four sg s i h.explicit ne),Layout.same_reg (keeps four sg t i h.explicit ne)]
  exact same.agree _ (ready.resolve_right ne) needed

end Slice

#print axioms Slice.Same.start
#print axioms Slice.Same.skip
#print axioms Slice.Same.step
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

namespace Slice
variable {p : Slice} {dirty : Bool}

theorem Same.prefix (same : p.Same dirty a s t) (safe : p.OK four sg dirty xs)
    (use : defined k xs a) (done : (body four sg xs s).2.2 = none) (ready : after a xs r)
    (need : p.relevant r) :
    (body four sg xs s).2.1.regs r = (body four sg (p.code xs) t).2.1.regs r := by
  induction xs generalizing a s t dirty with
  | nil => rw [after_nil] at ready; exact same.agree r ready need
  | cons i xs ih =>
    rw [after_cons] at ready
    have success : (execute four sg i s).2.2 = none ∧
        (body four sg xs (execute four sg i s).2.1).2.2 = none := by
      rw [body] at done
      generalize execute four sg i s = x at done ⊢
      obtain ⟨es,v,c⟩ := x
      cases c
      · exact ⟨rfl,done⟩
      · contradiction
    rw [body]
    simp only [success.1,code,List.filter_cons]
    split
    · rename_i selected
      obtain ⟨stop,next⟩ := same.step safe.1 selected use.1
      rw [body]
      simp only [stop]
      exact ih next safe.2 use.2 success.2 ready
    · rename_i stay
      exact ih (same.skip safe.1 stay) safe.2 use.2 success.2 ready

theorem Same.final (same : p.Same dirty a s t) (safe : p.OK four sg dirty (xs ++ ys))
    (scope : Scoped k (xs ++ ys) a) (done : (body four sg xs s).2.2 = none)
    (ready : after a xs r) (need : p.relevant r) :
    (body four sg xs s).2.1.regs r = (body four sg (p.code (xs ++ ys)) t).2.1.regs r := by
  rw [same.prefix safe.prefix scope.parts.1.uses done ready need]
  have moved := safe.prefix
  obtain ⟨v,run,_,_⟩ := moved.executes t
  have read (i) (hi : i ∈ p.code ys) : (info i).readsAll = false := by
    have mem : i ∈ p.code (xs ++ ys) := by
      rw [code,List.filter_append]; exact List.mem_append_right _ hi
    exact (safe.assign mem).choose_spec.explicit
  have clear : r ∉ written (p.code ys) :=
    fun m => scope.parts.2.fresh _ (code_written.mp m).1 ready
  rw [show p.code (xs ++ ys) = p.code xs ++ p.code ys from List.filter_append _ _, body_append,run]
  exact (preserves_reg read clear).symm

end Slice

#print axioms Slice.Same.prefix
#print axioms Slice.Same.final
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
abbrev Owner := Nat → Option Nat

def publicReg (o : Owner) : SSA.Set := fun r => o r = none

def keep (o : Owner) (i : Instruction w) :=
  (info i).dst.all fun r => (o r).isNone

def retain (o : Owner) (xs : List (Edit w)) := (edited xs).filter (keep o)

def action (o : Owner) : Edit w → Code w
  | .keep i => if keep o i then [i] else []
  | .select _ => []

variable {o : Owner} {e : Edit w} {es : List (Edit w)}

theorem kept (hit : (info i).dst = some d) : keep o i ↔ publicReg o d := by
  simp [keep,hit,publicReg]

theorem left (o : Owner) (es : List (Edit w)) (r : Nat) :
    r ∈ written (retain o es) ↔ r ∈ written (edited es) ∧ publicReg o r := by
  constructor
  · intro h
    obtain ⟨i,mem,dst⟩ := List.mem_filterMap.mp h
    obtain ⟨m,live⟩ := List.mem_filter.mp mem
    exact ⟨List.mem_filterMap.mpr ⟨i,m,dst⟩,(kept dst).mp live⟩
  · rintro ⟨h,live⟩
    obtain ⟨i,mem,dst⟩ := List.mem_filterMap.mp h
    exact List.mem_filterMap.mpr ⟨i,List.mem_filter.mpr ⟨mem,(kept dst).mpr live⟩,dst⟩

theorem retain_cons (o : Owner) (e : Edit w) (es : List (Edit w)) :
    retain o (e::es) = action o e ++ retain o es := by
  cases e with
  | select => rfl
  | keep i => cases h : keep o i <;> simp [retain,action,h]

structure Local (o : Owner) (es : List (Edit w)) : Prop where
  explicit : ∀ i ∈ original es, (info i).readsAll = false
  live : ∀ i ∈ retain o es, ∀ r ∈ required i, publicReg o r
  quiet : ∀ i ∈ edited es, ¬keep o i → (info i).effects = false

theorem Local.tail (h : Local o (e::es)) : Local o es := by
  refine ⟨fun _ m => h.explicit _ (List.mem_cons_of_mem _ m),?_,?_⟩
  · intro i m
    exact h.live _ (by rw [retain_cons]; exact List.mem_append_right _ m)
  · intro i m
    apply h.quiet i
    cases e with
    | select => exact m
    | keep => exact List.mem_cons_of_mem _ m

theorem pending (h : Local o (e::es)) (scope : Scoped k (e.src::original es) a)
    (m : r ∈ dsts (picks es)) : val (body four sg (action o e) s).2.1 r = val s r := by
  have ne : (info e.src).dst ≠ some r := fun eq => scope.tail.fresh _ (Join.member m) (.inr eq)
  cases e with
  | select => rfl
  | keep i =>
    rw [action]
    split
    · exact congrArg (Value.mk _) (preserves_reg (by
        intro j hj
        obtain rfl := List.mem_singleton.mp hj
        exact h.explicit _ List.mem_cons_self) (by simpa [written,Edit.src] using ne))
    · rfl

#print axioms kept
#print axioms left
#print axioms retain_cons
#print axioms Local.tail
#print axioms pending
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {o : Owner} {e : Join.Edit w} {es : List (Join.Edit w)} {prev : Nat}

def Forecast (four : Bool) (sg : Nat → Bool) (prev : Nat) (es : List (Join.Edit w)) (s t : Frame w) :=
  ∀ q ∈ picks es, ∀ pre post, original es = pre ++ q.inst :: post →
    (body four sg pre s).2.2 = none →
    val t q.dst = val (body four sg pre s).2.1 (q.value prev)

def current (o : Owner) (es : List (Join.Edit w)) : SSA.Set := fun r =>
  publicReg o r ∧ r ∉ dsts (picks es)

structure Ahead (o : Owner) (four : Bool) (sg : Nat → Bool) (prev : Nat)
    (es : List (Join.Edit w)) (s t : Frame w) : Prop where
  link : FrameLink (current o es) s t
  votes : Votes four sg prev es s
  values : Forecast four sg prev es s t

theorem Ahead.skip (h : Ahead o four sg prev (e::es) s t)
    (ok : Local o (e::es)) (scope : Scoped k (e.src::original es) a)
    (done : (execute four sg e.src s).2.2 = none)
    (link : FrameLink (current o es) (execute four sg e.src s).2.1
      (body four sg (action o e) t).2.1) :
    Ahead o four sg prev es (execute four sg e.src s).2.1 (body four sg (action o e) t).2.1 := by
  have sub : picks es ⊆ picks (e::es) := by
    cases e
    · exact List.Subset.refl _
    · exact fun _ m => List.mem_cons_of_mem _ m
  refine ⟨link,?_,?_⟩
  · intro q m pre post eq go
    have shape : original (e::es) = (e.src::pre) ++ q.inst::post := by rw [original_cons,eq]; rfl
    have hit := h.votes q (sub m) _ _ shape
    simp only [body,done] at hit
    exact hit go
  · intro q m pre post eq go
    have shape : original (e::es) = (e.src::pre) ++ q.inst::post := by rw [original_cons,eq]; rfl
    have hit := h.values q (sub m) _ _ shape
    simp only [body,done] at hit
    exact (pending ok scope (List.mem_map_of_mem m)).trans (hit go)

theorem Ahead.selected {q : Pick w} (h : Ahead o four sg prev (.select q::es) s t) :
    FrameLink (current o es) (execute four sg q.inst s).2.1 t := by
  refine ⟨h.link.world,?_⟩
  intro r m
  by_cases eq : r = q.dst
  · subst r
    have vote : Predicate.Matches (q.vote prev) (s.regs q.cond) := h.votes q List.mem_cons_self [] _ rfl rfl
    exact Layout.same_reg ((q.inst_value vote).trans (h.values q List.mem_cons_self [] _ rfl rfl).symm)
  · have prev : current o (.select q::es) r := by
      refine ⟨m.1,?_⟩
      exact fun bad => m.2 ((List.mem_cons.mp bad).resolve_left eq)
    exact (Layout.same_reg (keeps (r := r) four sg s q.inst rfl
      (fun e => eq (Option.some.inj e).symm))).trans (h.link.regs r prev)

#print axioms Ahead.skip
#print axioms Ahead.selected
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {o : Owner} {e : Join.Edit w} {es : List (Join.Edit w)} {prev : Nat}

theorem one (ok : Local o (e::es)) (scope : Scoped k (e.src::original es) a)
    (h : Ahead o four sg prev (e::es) s t) :
    ResultLink (current o es) (execute four sg e.src s) (body four sg (action o e) t) := by
  cases e with
  | select => exact ⟨rfl,rfl,h.selected⟩
  | keep i =>
    have rd : (info i).readsAll = false := ok.explicit _ List.mem_cons_self
    rw [action, Edit.src]
    split
    · rename_i stay
      have live : i ∈ retain o (.keep i::es) := by
        rw [retain_cons,action,if_pos stay]; exact List.mem_cons_self
      have reads : ∀ r ∈ required i, current o (.keep i::es) r := by
        intro r m
        exact ⟨ok.live _ live _ m,fun bad => scope.tail.fresh _ (Join.member bad) (.inl (scope.uses.1 r m))⟩
      obtain ⟨events,stop,state⟩ := h.link.step reads rd four sg
      have singleton : body four sg [i] t = execute four sg i t := by
        rw [body]
        generalize execute four sg i t = step
        obtain ⟨_,_,c⟩ := step
        cases c <;> simp [body]
      rw [singleton]
      exact ⟨events,stop,state.sub fun _ m => .inl m⟩
    · rename_i gone
      obtain ⟨d,assign⟩ := assignment (ok.quiet i List.mem_cons_self gone)
      rw [assign.one]
      refine ⟨rfl,rfl,⟨h.link.world,?_⟩⟩
      intro r m
      have diff : d ≠ r := fun eq => gone ((kept assign.dst).mpr (eq.symm ▸ m.1))
      simpa only [write, dif_neg diff,body] using h.link.regs r m

theorem parallel (ok : Local o es) (scope : Scoped k (original es) a)
    (h : Ahead o four sg prev es s t) :
    let x := body four sg (original es) s
    let y := body four sg (retain o es) t
    x.1 = y.1 ∧ x.2.2 = y.2.2 ∧ x.2.1.world = y.2.1.world ∧
      (x.2.2 = none → FrameLink (publicReg o) x.2.1 y.2.1) := by
  induction es generalizing a s t with
  | nil => exact ⟨rfl,rfl,h.link.world,fun _ => h.link.sub (fun r m => ⟨m, List.not_mem_nil⟩)⟩
  | cons e es ih =>
    obtain ⟨events,stop,link⟩ := one ok scope h
    have cont := fun done => ih ok.tail scope.tail (h.skip ok scope done link)
    rw [original_cons,body,retain_cons,body_append]
    generalize execute four sg e.src s = x, body four sg (action o e) t = y at *
    obtain ⟨es,l,c⟩ := x
    obtain ⟨fs,r,z⟩ := y
    simp only at events stop
    subst fs z
    cases c with
    | none =>
      obtain ⟨same,rest⟩ := cont rfl
      exact ⟨congrArg (es ++ ·) same,rest⟩
    | some =>
      exact ⟨rfl,rfl,link.world,by simp⟩

#print axioms one
#print axioms parallel
end Optimizer.Sir.Execution.Motion
