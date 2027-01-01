import SirOutcomeEmit
import SirPasses
import SirPlane
import SirSSAPipeline

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}

/-- One reconstructed predicate at a use site. Every equality below is a
    type or emission check. Correctness is derived from the generated code. -/
structure Column (w : Nat → Nat) (sg : Nat → Bool) (src n : Nat) (truth : Nat → Nat → Bool) where
  param : Nat
  ids : List Nat
  code : Code w
  result : Nat
  hit : ∃ i < n, truth param i
  size : w result = w param
  sign : sg result = sg param
  gen : emit w src (build n (truth param)) ids = some (code,result)

variable {cs : List (Column w sg src n truth)} {c : Column w sg src n truth}

def names (cs : List (Column w sg src n truth)) := cs.map Column.param

def lookup : List (Column w sg src n truth) → Nat → Nat
  | [], x => x
  | c::cs, x => if x = c.param then c.result else lookup cs x

theorem types (cs : List (Column w sg src n truth)) (r : Nat) :
    w (lookup cs r) = w r ∧ sg (lookup cs r) = sg r := by
  induction cs with
  | nil => exact ⟨rfl,rfl⟩
  | cons c cs ih =>
    rw [lookup]
    split
    · subst r; exact ⟨c.size,c.sign⟩
    exact ih

def replace (cs : List (Column w sg src n truth)) : Subst w sg :=
  ⟨lookup cs, fun x => (types cs x).1, fun x => (types cs x).2⟩

theorem other (outside : r ∉ names cs) : lookup cs r = r := by
  induction cs with
  | nil => rfl
  | cons c cs ih =>
    simp only [names, List.map_cons,List.mem_cons,not_or] at outside
    exact (if_neg outside.1).trans (ih outside.2)

inductive Ready (w : Nat → Nat) (sg : Nat → Bool) (src n : Nat) (truth : Nat → Nat → Bool) :
    SSA.Set → List (Column w sg src n truth) → Prop where
  | nil (a : SSA.Set) : Ready w sg src n truth a []
  | cons {a : SSA.Set} {c : Column w sg src n truth} {cs}
      (slots : Fresh.Slots w a (widths n (build n (truth c.param))) c.ids)
      (fresh : ¬a c.result)
      (later : Ready w sg src n truth (add a c.result) cs) :
      Ready w sg src n truth a (c :: cs)

theorem Ready.outside (ready : Ready w sg src n truth a cs) (mem : r ∈ names cs) :
    ¬a (lookup cs r) := by
  induction ready with
  | nil => contradiction
  | @cons a c cs _ free _ ih =>
    rw [lookup]
    split
    · exact free
    · rename_i ne; exact fun h => ih ((List.mem_cons.mp mem).resolve_left ne) (.inl h)

theorem Ready.idem (ready : Ready w sg src n truth a cs)
    (params : ∀ x ∈ names cs, a x) (r : Nat) :
    (replace cs).name ((replace cs).name r) = (replace cs).name r := by
  change lookup cs (lookup cs r) = lookup cs r
  by_cases m : r ∈ names cs
  · exact other (fun h => ready.outside m (params _ h))
  · rw [other m,other m]

theorem Ready.run (ready : Ready w sg src n truth a cs)
    (sel : holds s src n i) (live : a src) (hi : i < n) (four : Bool) :
    ∃ t, body four sg (cs.flatMap Column.code) s = ([],t,none) ∧ FrameLink a s t ∧
      ∀ x ∈ names cs, flag t (lookup cs x) (truth x i) := by
  induction ready generalizing s with
  | nil => exact ⟨s,rfl,FrameLink.refl _ s,fun _ m => False.elim (List.not_mem_nil m)⟩
  | @cons a c cs slots _ _ ih =>
    obtain ⟨xs,d,gen,u,run,keep,value⟩ := column (sg := sg) (four := four) c.hit hi sel live slots
    obtain ⟨rfl,rfl⟩ := Prod.mk.inj (Option.some.inj (gen.symm.trans c.gen))
    obtain ⟨v,tail,rest,results⟩ := ih (sel.read keep live) (.inl live)
    refine ⟨v,by simp [body_append,run,tail],⟨keep.world.trans rest.world,
      fun x h => (keep.regs x h).trans (rest.regs x (.inl h))⟩,?_⟩
    intro x p
    rw [lookup]
    split
    · subst x; exact value.read rest (.inr rfl)
    · rename_i ne; exact results x ((List.mem_cons.mp p).resolve_left ne)

#print axioms types
#print axioms Ready.idem
#print axioms Ready.run
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
variable {ps args : List Nat} {l u v : Frame w} {f : Subst w sg}

theorem drop_transfer {live : Live} {b : SSA.Set}
    (same : ∀ r ∈ args, val s r = val t (f.name r)) (acc : FrameLink b l u)
    (keep : ∀ r, b r → live r)
    (fit : ps.map w = args.map w) :
    ∃ x y, transfer s ps args l = some x ∧
      transfer t (remove (dead live ps) ps) (remove (dead live ps) (args.map f.name)) u = some y ∧
      FrameLink b x y := by
  have len : ps.length = (args.map f.name).length := by
    simpa using congrArg List.length fit
  rw [remove_params, remove_args _ _ _ len]
  clear len
  induction ps generalizing args l u with
  | nil => cases args with
    | nil => exact ⟨_,_,rfl,rfl,acc⟩
    | cons => contradiction
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons x xs =>
      obtain ⟨eq,rest⟩ := List.cons.inj fit
      have tail : ∀ r ∈ xs, val s r = val t (f.name r) := fun r m => same r (List.mem_cons_of_mem _ m)
      by_cases hp : live p
      · have hy := (f.width x).trans eq.symm
        have hd := same x List.mem_cons_self
        simp only [List.map_cons,filterArgs,List.filter_cons,hp,↓reduceIte,transfer,
          eq.symm,hy,↓reduceDIte,Subst.cast_congr hy eq.symm hd.symm]
        exact ih tail ((acc.assign p (eq.symm ▸ s.regs x)).sub fun _ m => .inl m) rest
      · simp only [List.map_cons,filterArgs,List.filter_cons,hp,transfer,
          eq.symm,↓reduceDIte]
        refine ih tail ⟨acc.world,?_⟩ rest
        intro r m
        have ne : p ≠ r := by rintro rfl; exact hp (keep _ m)
        simp [write,ne,acc.regs r m]

theorem append_transfer (tr : transfer t ps args l = some u)
    (live : ¬a src) (value : holds t tmp n i) (size : w src = width n) :
    ∃ v, transfer t (ps ++ [src]) (args ++ [tmp]) l = some v ∧
      holds v src n i ∧ FrameLink a u v := by
  induction ps generalizing args l with
  | nil =>
    cases args with
    | cons => contradiction
    | nil =>
      cases tr
      have eq : w tmp = w src := (congrArg Value.width value).trans size.symm
      simp only [List.nil_append,transfer,eq,↓reduceDIte]
      refine ⟨_,rfl,?_,rfl,?_⟩
      · rw [holds,show Value.mk (width n) (encoded n i) = val t tmp from value.symm]
        simp only [val,write,↓reduceDIte]
        generalize t.regs tmp = word
        generalize w tmp = d at *
        subst d; rfl
      · intro r m
        have ne : src ≠ r := by rintro rfl; exact live m
        simp [write,ne]
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons x xs =>
      simp only [transfer,List.cons_append] at tr ⊢
      split at tr
      · rename_i fit
        rw [dif_pos fit]
        exact ih tr
      · contradiction

#print axioms drop_transfer
#print axioms append_transfer
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}

/-- Jump and switch have no polarity. The two destinations of a branch
    may be identical, so the predecessor and target alone are insufficient. -/
abbrev Port := Option Bool
abbrev Stamp := Nat × Nat

structure Plan (w : Nat → Nat) (sg : Nat → Bool) where
  merge : Nat
  selector : Nat
  n : Nat
  size : w selector = width n
  keep : Live
  privateSel : ¬keep selector
  dropped : List Nat
  hidden : ∀ r ∈ dropped, ¬keep r
  raw : List Nat := []
  unobserved : raw ⊆ dropped
  truth : Nat → Nat → Bool
  zone : Nat → Bool
  columns : Nat → List (Column w sg selector n truth)
  stamps : Nat → List Stamp
  index : Nat → Port → Stamp

namespace Plan
variable (p : Plan w sg)

def reserved (r : Nat) := p.keep r ∨ r ∈ p.dropped ∨ r = p.selector
def access (pc r : Nat) := p.keep r ∨ r ∈ names (p.columns pc)
def remap (pc : Nat) := replace (p.columns pc)

/-- Only a predicate used exclusively as a raw branch or switch input may
    change its mask. This frame is used in the proof, not in the output. -/
def clean (s : Frame w) : Frame w :=
  {s with regs := fun r => if r ∈ p.raw then ⟨(s.regs r).payload,0⟩ else s.regs r}

def adjust (r : Nat) (v : Value) : Value :=
  if r ∈ p.raw then ⟨v.width,⟨v.word.payload,0⟩⟩ else v

theorem clean_val (s : Frame w) (r : Nat) : val (p.clean s) r = p.adjust r (val s r) := by
  simp only [val,clean,adjust]; split <;> rfl

@[simp] theorem payload (s : Frame w) (r : Nat) :
    ((p.clean s).regs r).payload = (s.regs r).payload := by
  simp only [clean]; split <;> rfl

theorem kept (s : Frame w) (r : Nat) (live : p.keep r) :
    (p.clean s).regs r = s.regs r := by
  have ne : r ∉ p.raw := fun hit => p.hidden r (p.unobserved hit) live
  simp [clean,ne]

def represents (pc : Nat) (s t : Frame w) :=
  p.zone pc → ∃ j < p.n, holds t p.selector p.n j ∧
    ∀ r ∈ p.dropped, flag (p.clean s) r (p.truth r j)

structure Link (pc : Nat) (s t : Frame w) : Prop where
  visible : FrameLink (fun r => p.keep r) s t
  flags : p.represents pc s t

def issue (xs : List Stamp) := xs.map fun st => literal w st.1 st.2

def rebuild (pc : Nat) := (p.columns pc).flatMap Column.code
def code (pc : Nat) (xs : Code w) :=
  p.rebuild pc ++ xs.map (p.remap pc).inst ++ issue (w := w) (p.stamps pc)

structure Prepared (pc : Nat) (b : Block w) : Prop where
  uses : names (p.columns pc) ⊆ p.dropped
  whereUsed : p.columns pc ≠ [] → p.zone pc
  fresh : Ready w sg p.selector p.n p.truth p.reserved (p.columns pc)
  defined : SSA.defined b.term b.instructions (p.access pc)
  explicit : ∀ i ∈ b.instructions, (info i).readsAll = false
  data : SSA.defined .ret b.instructions (fun r => r ∉ p.raw)
  args : ∀ e ∈ successors b.term, ∀ r ∈ e.args, r ∉ p.raw
  retained : ∀ r ∈ written b.instructions, p.keep r
  distinct : ((p.stamps pc).map Prod.fst).Nodup
  slots : ∀ x ∈ p.stamps pc, w x.1 = width p.n ∧ x.1 ≠ p.selector ∧
    ∀ r, p.access pc r → (p.remap pc).name r ≠ x.1

variable {p} {pc : Nat} {b : Block w}

theorem Prepared.reserved (h : p.Prepared pc b) :
    ∀ x ∈ names (p.columns pc), p.reserved x :=
  fun _ m => .inr (.inl (h.uses m))

theorem Prepared.idem (h : p.Prepared pc b) :
    ∀ x, (p.remap pc).name ((p.remap pc).name x) = (p.remap pc).name x :=
  h.fresh.idem h.reserved

theorem Prepared.fixed (h : p.Prepared pc b) (live : p.keep r) :
    (p.remap pc).name r = r :=
  other (fun m => p.hidden _ (h.uses m) live)

theorem Prepared.stable (h : p.Prepared pc b) :
    (p.remap pc).Stable b.instructions := by
  intro d m x
  refine ⟨fun eq => ?_,by rintro rfl; exact h.fixed (h.retained _ m)⟩
  by_cases hx : x ∈ names (p.columns pc)
  · subst d
    exact False.elim (h.fresh.outside hx (.inl (h.retained _ m)))
  · exact (other hx).symm.trans eq

theorem Prepared.start (h : p.Prepared pc b) (link : p.Link pc s t) (four : Bool) :
    ∃ u, body four sg (p.rebuild pc) t = ([],u,none) ∧
      (p.remap pc).Match (p.access pc) (p.clean s) u ∧ p.represents pc s u := by
  by_cases none : p.columns pc = []
  · refine ⟨t,by simp [rebuild,none,body],⟨link.visible.world,?_⟩,link.flags⟩
    intro x mem
    have live : p.keep x := by simpa [access,none,names] using mem
    rw [h.fixed live]; simp [val,p.kept s _ live,link.visible.regs _ live]
  obtain ⟨j,hj,tagged,known⟩ := link.flags (h.whereUsed none)
  obtain ⟨v,step,rest,results⟩ := h.fresh.run tagged (.inr (.inr rfl)) hj four
  refine ⟨v,step,⟨link.visible.world.trans rest.world,?_⟩,
    fun _ => ⟨j,hj,tagged.read rest (.inr (.inr rfl)),known⟩⟩
  rintro x (live | hit)
  · rw [h.fixed live]; simp [val,p.kept s _ live,link.visible.regs _ live,rest.regs _ (.inl live)]
  · exact (known _ (h.uses hit)).trans (results x hit).symm

#print axioms Prepared.stable
#print axioms Prepared.start
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
namespace Plan
variable {p : Plan w sg} {pc : Nat} {b : Block w}

/-- Predecessor code materializes *all* its outgoing tags before deciding
    which edge to take. In particular, a second tag cannot clobber the first. -/
theorem issue_ok (xs : List Stamp) (ds : (xs.map Prod.fst).Nodup)
    (ok : ∀ x ∈ xs, w x.1 = width n ∧ ¬a x.1) (s : Frame w) (sg : Nat → Bool) (four : Bool) :
    ∃ t, body four sg (issue (w := w) xs) s = ([],t,none) ∧ FrameLink a s t ∧
      ∀ x ∈ xs, holds t x.1 n x.2 := by
  induction xs generalizing s a with
  | nil => exact ⟨_,rfl,FrameLink.refl _ _,by simp⟩
  | cons st xs ih =>
    obtain ⟨fit,free⟩ := ok _ List.mem_cons_self
    obtain ⟨t,step,value,left⟩ := literal_value (four := four) (sg := sg) s st.2 fit
    have keep := extend (FrameLink.refl _ s) free left
    obtain ⟨ne,ds⟩ := List.nodup_cons.mp ds
    have ready : ∀ x ∈ xs, w x.1 = width n ∧ ¬add a st.1 x.1 := by
      intro x m
      obtain ⟨size,nm⟩ := ok x (List.mem_cons_of_mem _ m)
      exact ⟨size, fun hit => ne (List.mem_map.mpr ⟨x,m,hit.resolve_left nm⟩)⟩
    obtain ⟨u,rest,link,tagged⟩ := ih ds ready t
    unfold issue at rest
    refine ⟨u,by simp [issue,body,step,rest],
      ⟨keep.world.trans link.world, fun r m => (keep.regs r m).trans (link.regs r (.inl m))⟩,?_⟩
    intro x m
    rcases List.mem_cons.mp m with rfl | tail
    · exact value.read link (.inr rfl)
    · exact tagged x tail

theorem Prepared.usesTerm (h : p.Prepared pc b) : ∀ r ∈ termUses b.term, p.access pc r := by
  intro r m
  exact (h.defined.terminal r m).elim id fun hr => .inl (h.retained _ hr)

def history (p : Plan w sg) (pc : Nat) (s t : Frame w) :=
  (p.remap pc).Match (p.access pc) (p.clean s) t ∧ p.represents pc s t ∧
  ∀ x ∈ p.stamps pc, holds t x.1 p.n x.2

theorem Prepared.issue (h : p.Prepared pc b)
    (link : (p.remap pc).Match (p.access pc) (p.clean s) t) (saved : p.represents pc s t) (four : Bool) :
    ∃ u, body four sg (issue (p.stamps pc)) t = ([],u,none) ∧ p.history pc s u := by
  let a := add ((p.remap pc).image (p.access pc)) p.selector
  have ok : ∀ x ∈ p.stamps pc, w x.1 = width p.n ∧ ¬a x.1 := by
    intro x m
    obtain ⟨fit,free,away⟩ := h.slots x m
    refine ⟨fit,?_⟩
    rintro (⟨r,mem,eq⟩|eq)
    · exact away r mem eq
    · exact free eq
  obtain ⟨u,run,keep,values⟩ := issue_ok _ h.distinct ok t sg four
  refine ⟨_,run,⟨link.world.trans keep.world,?_⟩,?_,values⟩
  · intro r m
    rw [link.regs _ m]
    simp only [val,keep.regs _ (.inl ⟨r,m,rfl⟩)]
  · intro inside
    obtain ⟨i,lt,tagged,known⟩ := saved inside
    exact ⟨i,lt,tagged.read keep (.inr rfl),known⟩

#print axioms issue_ok
#print axioms Prepared.issue
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
namespace Plan
variable {p : Plan w sg} {pc : Nat} {b : Block w}

theorem Prepared.carry (h : p.Prepared pc b) (saved : p.represents pc s t) (four : Bool) :
    p.represents pc (body four sg b.instructions s).2.1
      (body four sg (b.instructions.map (p.remap pc).inst) t).2.1 := by
  intro inside
  obtain ⟨i,lt,tagged,known⟩ := saved inside
  have explicit : ∀ x ∈ b.instructions.map (p.remap pc).inst, (info x).readsAll = false := by
    intro x m
    obtain ⟨y,mem,rfl⟩ := List.mem_map.mp m
    rw [Subst.explicit,h.explicit _ mem]
  have untouched : p.selector ∉ written (b.instructions.map (p.remap pc).inst) := by
    rw [Subst.written_map]
    exact fun m => p.privateSel (h.retained _ m)
  refine ⟨i,lt,?_,fun r m => ?_⟩
  · simpa only [holds,val,preserves_reg explicit untouched] using tagged
  · have free : r ∉ written b.instructions := fun occurs => p.hidden _ m (h.retained _ occurs)
    simpa only [flag,val,clean,preserves_reg h.explicit free] using known r m

theorem Prepared.clean_body (h : p.Prepared pc b) (s : Frame w) (four : Bool) :
    let x := body four sg b.instructions s
    let y := body four sg b.instructions (p.clean s)
    x.1 = y.1 ∧ x.2.2 = y.2.2 ∧ x.2.1.world = y.2.1.world ∧
      (x.2.2 = none → p.clean x.2.1 = y.2.1) := by
  have link : FrameLink (fun r => r ∉ p.raw) s (p.clean s) :=
    ⟨rfl,fun r absent => by simp [clean,absent]⟩
  obtain ⟨es,stop,world,post⟩ := link.same_body h.data h.explicit four sg
  refine ⟨es,stop,world,?_⟩
  intro done
  have eq : ∀ {x y : Frame w}, x.world = y.world → x.regs = y.regs → x = y := by
    rintro ⟨⟨⟩,_,_⟩ ⟨⟨⟩,_,_⟩ rfl rfl
    rfl
  refine eq world ?_
  funext r
  by_cases raw : r ∈ p.raw
  · have free : r ∉ written b.instructions :=
      fun hit => p.hidden r (p.unobserved raw) (h.retained _ hit)
    simp only [clean,raw,↓reduceIte,preserves_reg h.explicit free]
  · simpa only [clean,if_neg raw] using (post done).regs r (.inl raw)

theorem Prepared.code_ok (h : p.Prepared pc b) (link : p.Link pc s t) (four : Bool) :
    let x := body four sg b.instructions s
    let y := body four sg (p.code pc b.instructions) t
    x.1 = y.1 ∧ x.2.2 = y.2.2 ∧ x.2.1.world = y.2.1.world ∧
      (x.2.2 = none → p.history pc x.2.1 y.2.1) := by
  obtain ⟨u,beg,match₁,saved⟩ := h.start link four
  obtain ⟨es₀,stop₀,eq₀,post₀⟩ := h.clean_body s four
  obtain ⟨es₁,stop₁,eq₁,post⟩ := match₁.body h.idem h.defined h.explicit h.stable four
  have es := es₀.trans es₁
  have stop := stop₀.trans stop₁
  have eq := eq₀.trans eq₁
  have afterCode := h.carry saved four
  simp only [code,List.append_assoc,body_append,beg,List.nil_append]
  generalize body four sg b.instructions s = l,
    body four sg (b.instructions.map (p.remap pc).inst) u = r at *
  obtain ⟨ls,x,st⟩ := l
  obtain ⟨rs,y,tgt⟩ := r
  simp only at es stop
  subst rs tgt
  cases st with
  | some => exact ⟨rfl,rfl,eq,by simp⟩
  | none =>
    have recorded : (p.remap pc).Match (p.access pc) (p.clean x) y := by
      rw [post₀ rfl]
      obtain ⟨world,regs⟩ := post stop₀.symm
      exact ⟨world,fun r m => regs r (.inl m)⟩
    obtain ⟨z,run,state⟩ := h.issue recorded afterCode four
    simp only [run,List.append_nil]
    exact ⟨trivial,trivial,state.1.world,fun _ => state⟩

#print axioms Prepared.carry
#print axioms Prepared.code_ok
end Plan
end Optimizer.Sir.Execution.OutcomePhi
