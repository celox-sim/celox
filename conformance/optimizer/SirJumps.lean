import SirIfConversion
import SirSelection

namespace Optimizer.Sir.Execution.SSA
open Dce
variable {w : Nat → Nat} {a b : Set} {xs ys : Code w} {k t : Terminator}

theorem written_append (xs ys : Code w) : written (xs ++ ys) = written xs ++ written ys :=
  List.filterMap_append

theorem after_append (a : Set) (xs ys : Code w) :
    after a (xs ++ ys) = after (after a xs) ys := by
  funext r
  simp [after,written_append,or_assoc]

theorem defined.append (h : defined t xs a) (tail : defined k ys (after a xs)) :
    defined k (xs ++ ys) a := by
  induction xs generalizing a with
  | nil => rw [after_nil] at tail; exact tail
  | cons i xs ih =>
    rw [after_cons] at tail
    exact ⟨h.1, ih h.2 tail⟩

theorem defined.finish (h : defined t xs a) (term : ∀ r ∈ termUses k, after a xs r) :
    defined k xs a := by
  have last : defined k ([] : Code w) (after a xs) := term
  simpa only [List.append_nil] using h.append last

theorem after.mono {x : Nat} (h : ∀ r, a r → b r) (m : after a xs x) : after b xs x :=
  m.imp_left (h _)

end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce
variable {w : Nat → Nat} {a : SSA.Set} {xs : List (Choice w)}
  {ds : List (Deposit w)} {c r : Nat}

theorem Choice.inputs (x : Choice w) (hc : a c) (hy : a x.yes) (hn : a x.no) :
    defined .ret (x.emit c) a ∧ after a (x.emit c) x.out := by
  unfold emit
  split
  · split
    · rename_i eq
      exact ⟨by simp [defined,termUses,successors,Projected.controlUses], .inl (eq.symm ▸ hy)⟩
    · simp [defined,termUses,successors,Projected.controlUses,required,info,pureDef,hy,after,written]
  · simp [defined,termUses,successors,Projected.controlUses,required,info,pureDef,hy,hn,hc,after,written]

theorem selected (hc : a c) (inputs : ∀ x ∈ xs, a x.yes ∧ a x.no) :
    defined .ret (selectAll c xs) a ∧ ∀ r ∈ outs xs, after a (selectAll c xs) r := by
  induction xs generalizing a with
  | nil =>
    exact ⟨by simp [selectAll,defined,termUses,successors,Projected.controlUses],by simp [outs]⟩
  | cons x xs ih =>
    obtain ⟨y,n⟩ := inputs x List.mem_cons_self
    obtain ⟨ok,ready⟩ := x.inputs hc y n
    obtain ⟨next,more⟩ := ih (a := after a (x.emit c)) (.inl hc) (by
      intro z m
      obtain ⟨l,r⟩ := inputs z (List.mem_cons_of_mem _ m)
      exact ⟨.inl l,.inl r⟩)
    refine ⟨ok.append next,?_⟩
    intro r m
    change after a (x.emit c ++ selectAll c xs) r
    rw [after_append]
    rcases List.mem_cons.mp m with rfl | tail
    · exact .inl ready
    · exact more _ tail

theorem published (hc : a c) (inputs : ∀ d ∈ ds, a d.pair.yes ∧ a d.pair.no) :
    defined .ret (publish c ds) a := by
  induction ds generalizing a with
  | nil => simp [publish,defined,termUses,successors,Projected.controlUses]
  | cons d ds ih =>
    obtain ⟨y,n⟩ := inputs d List.mem_cons_self
    obtain ⟨ok,out⟩ := d.pair.inputs hc y n
    let store : Instruction w := .store d.addr d.offset d.bits d.pair.out d.fit
    change defined _ ((d.pair.emit c ++ [store]) ++ publish c ds) _
    rw [List.append_assoc]
    apply ok.append
    refine ⟨?_,ih (.inl (.inl hc)) ?_⟩
    · intro x m
      have use : x ∈ [d.pair.out] := by
        unfold store at m
        cases h : d.bits <;> simp [required,h,info,effect] at m <;> simp [m]
      exact (List.mem_singleton.mp use).symm ▸ out
    · intro t m
      obtain ⟨u,v⟩ := inputs t (List.mem_cons_of_mem _ m)
      exact ⟨.inl (.inl u),.inl (.inl v)⟩

#print axioms defined.append
#print axioms Choice.inputs
#print axioms selected
#print axioms published
end Optimizer.Sir.Execution.Diamond

/- Removing a parameter-only block replaces simultaneous block arguments
   in the copied terminator. The environment is built from the original
   snapshot. An argument is never substituted into a later argument. -/
namespace Optimizer.Sir.Execution.Bypass
open SSA Dce

variable {w : Nat → Nat} {s t acc : Frame w} {ps xs : List Nat} {r : Nat}

def lookup : List Nat → List Nat → Nat → Nat
  | p::ps, x::xs, r => if p = r ∧ r ∉ ps then x else lookup ps xs r
  | _, _, r => r

theorem untouched (miss : r ∉ ps) (xs : List Nat) : lookup ps xs r = r := by
  induction ps generalizing xs with
  | nil => rfl
  | cons p ps ih =>
    simp only [List.mem_cons, not_or] at miss
    cases xs <;> simp [lookup, Ne.symm miss.1, ih miss.2]

theorem found (fit : ps.map w = xs.map w) (m : r ∈ ps) :
    lookup ps xs r ∈ xs ∧ w (lookup ps xs r) = w r := by
  induction ps generalizing xs with
  | nil => contradiction
  | cons p ps ih =>
    cases xs with
    | nil => contradiction
    | cons x xs =>
      obtain ⟨hw,tail⟩ := List.cons.inj fit
      rw [lookup]
      split
      next yes => exact ⟨List.mem_cons_self, hw.symm.trans (congrArg w yes.1)⟩
      next no =>
        have rest : r ∈ ps := by
          rcases List.mem_cons.mp m with eq | old
          · exact Classical.byContradiction (fun bad => no ⟨eq.symm,bad⟩)
          · exact old
        exact (ih tail rest).imp_left (List.mem_cons_of_mem _)

theorem actual (tr : transfer s ps xs acc = some t) (m : r ∈ ps) :
    val t r = val s (lookup ps xs r) := by
  induction ps generalizing acc xs with
  | nil => contradiction
  | cons p ps ih =>
    cases xs with
    | nil => contradiction
    | cons x xs =>
      simp only [transfer] at tr
      split at tr
      next width =>
        by_cases old : r ∈ ps
        · rw [lookup, if_neg (fun h => h.2 old)]
          exact ih tr old
        · obtain rfl := (List.mem_cons.mp m).resolve_right old
          rw [lookup, if_pos ⟨rfl, old⟩, Subst.transfer_keeps old tr]
          simp only [val, write, ↓reduceDIte]
          clear tr
          generalize s.regs x = v
          generalize w x = n at *
          subst n; rfl
      next => contradiction

def subst (fit : ps.map w = xs.map w) : Subst w (fun _ => false) where
  name := lookup ps xs
  width := fun r => by
    by_cases m : r ∈ ps
    · exact (found fit m).2
    · rw [untouched m]
  sign := fun _ => rfl

theorem mapped (fit : ps.map w = xs.map w) (k : Terminator) (tr : transfer s ps xs s = some t) :
    choose ((subst fit).term k) s = Sum.map (subst fit).edge id (choose k t) := by
  have eq (r : Nat) : val s ((subst fit).name r) = val t r := by
    by_cases m : r ∈ ps
    · exact (actual tr m).symm
    · simp only [subst, untouched m, Subst.transfer_keeps m tr]
  cases k with
  | branch c =>
    have same := Subst.value_congr (fun x => x.payload = 0) (eq c)
    simp only [Subst.term, choose, same, Sum.map_inl]
    split <;> rfl
  | switch c =>
    have same := Subst.value_congr (fun x => x.payload.toNat) (eq c)
    simp [Subst.term, choose, same, Subst.edge]
  | _ => rfl

theorem mapped_values (fit : ps.map w = xs.map w) (tr : transfer s ps xs s = some t)
    (e : Edge) : ((subst fit).edge e).args.map (val s) = e.args.map (val t) := by
  rw [Subst.edge]; simp only [List.map_map]
  apply List.map_congr_left
  intro x _
  by_cases m : x ∈ ps
  · exact (actual tr m).symm
  · simp only [Function.comp_apply, subst, untouched m, Subst.transfer_keeps m tr]

theorem mapped_widths (fit : ps.map w = xs.map w) (e : Edge) :
    ((subst fit).edge e).args.map w = e.args.map w := by
  simp only [Subst.edge, List.map_map, Function.comp_def, (subst fit).width]

#print axioms found
#print axioms actual
#print axioms mapped
#print axioms mapped_values
#print axioms mapped_widths
end Optimizer.Sir.Execution.Bypass

/- One batch of parameter-only jump inlining. The selected blocks form
   an independent set. Every predecessor entering one is an unconditional
   jump and every observable use of its parameters is in its terminator. -/
namespace Optimizer.Sir.Execution.Bypass
open SSA Dce

structure Plan (u : FiniteUnit) where
  hide : Nat → Bool
  keep : ¬hide u.code.entry
  empty : ∀ j, hide j → ∀ b, u.code.blocks j = some b → b.instructions = []
  localUse : ∀ j, hide j → ∀ b, u.code.blocks j = some b →
    ∀ r ∈ b.params, ∀ i a, u.code.blocks i = some a →
      r ∈ reads a.term a.instructions → i = j
  jumps : ∀ i a, u.code.blocks i = some a → ∀ e ∈ successors a.term, hide e.target →
    a.term = .jump e ∧ ¬hide i

namespace Plan
variable {u : FiniteUnit} {i j : Nat} {b t : Block u.code.width} {e : Edge}
  (p : Plan u)

def stays (p : Plan u) (k : Terminator) := ∀ e ∈ successors k, ¬p.hide e.target

def rewrite : Terminator → Terminator
  | .jump e =>
    if p.hide e.target then
      match u.code.blocks e.target with
      | some b =>
        if fit : b.params.map u.code.width = e.args.map u.code.width then (subst fit).term b.term
        else .jump e
      | none => .jump e
    else .jump e
  | k => k

inductive View (p : Plan u) : Terminator → Terminator → Prop where
  | skip {k} (clear : p.stays k) : View p k k
  | hop {e : Edge} {t : Block u.code.width} (gone : p.hide e.target)
      (ht : u.code.blocks e.target = some t)
      (fit : t.params.map u.code.width = e.args.map u.code.width) :
      View p (.jump e) ((subst fit).term t.term)

theorem view (hb : u.code.blocks i = some b) : View p b.term (p.rewrite b.term) := by
  by_cases clear : p.stays b.term
  · have eq : p.rewrite b.term = b.term := by
      generalize b.term = k at *
      cases k with
      | jump e => rw [rewrite, if_neg (clear e List.mem_cons_self)]
      | _ => rfl
    rw [eq]; exact .skip clear
  · have ex : ∃ e ∈ successors b.term, p.hide e.target :=
      Classical.byContradiction (fun no => clear (fun e m h => no ⟨e,m,h⟩))
    obtain ⟨e, he, gone⟩ := ex
    obtain ⟨t, ht, fit⟩ := FiniteUnit.target_block hb he
    rw [(p.jumps _ _ hb _ he gone).1, rewrite, if_pos gone, ht]
    simp only [dif_pos fit]
    exact .hop gone ht fit

theorem path (hb : u.code.blocks i = some b) (mem : e ∈ successors (p.rewrite b.term)) :
    ¬p.hide e.target ∧ (∃ c, u.code.blocks e.target = some c ∧
      c.params.map u.code.width = e.args.map u.code.width) ∧
    (e.target ∈ edges u i ∨ ∃ z, p.hide z ∧ z ∈ edges u i ∧ e.target ∈ edges u z) := by
  generalize eq : p.rewrite b.term = k at mem
  have v := p.view hb
  rw [eq] at v
  generalize orig : b.term = old at v
  cases v with
  | skip ok =>
    rw [← orig] at ok mem
    exact ⟨ok _ mem, FiniteUnit.target_block hb mem, .inl (edge_in hb mem)⟩
  | @hop a t gone ht fit =>
    rw [Subst.successors_term] at mem
    obtain ⟨d, hd, rfl⟩ := List.mem_map.mp mem
    obtain ⟨c,hc,types⟩ := FiniteUnit.target_block ht hd
    refine ⟨fun bad => (p.jumps _ _ ht _ hd bad).2 gone, ⟨c,hc,types.trans
      (mapped_widths fit d).symm⟩, .inr ⟨_,gone,edge_in hb ?_,edge_in (e := d) ht hd⟩⟩
    rw [orig]; exact List.mem_cons_self

def block (b : Block u.code.width) := { b with term := p.rewrite b.term }

def change : ExecutionUnit := { u.code with blocks := fun i => (u.code.blocks i).map p.block }

def unit : FiniteUnit where
  code := p.change
  keys := u.keys
  covers := by
    intro i b hb
    obtain ⟨a, ha, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ ha
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨b,hb⟩ := u.entry_block
      exact ⟨p.block b, by simp [change,hb]⟩
    intro i b hb e m
    obtain ⟨a, ha, rfl⟩ := Option.map_eq_some_iff.mp hb
    obtain ⟨c,hc,fit⟩ := (p.path ha m).2.1
    exact ⟨p.block c, by simp [change,hc],fit⟩

theorem finish_eq (k : Terminator) (s : Frame u.code.width) :
    finish p.change k s = finish u.code k s := by
  simp only [finish,change]
  cases choose k s with
  | inr => rfl
  | inl e =>
    simp only
    cases u.code.blocks e.target with
    | none => rfl
    | some b =>
      simp only [Option.map_some, Option.bind_some, block]
      cases transfer s b.params e.args s <;> rfl

#print axioms view
#print axioms path
#print axioms unit
#print axioms finish_eq
end Plan
end Optimizer.Sir.Execution.Bypass

namespace Optimizer.Sir.Execution.Bypass.Plan
open SSA Dce
variable {u : FiniteUnit} {i j r x : Nat} {b : Block u.code.width} {ys : List Nat}
  (p : Plan u)

theorem expand (kept : ¬p.hide x)
    (h : Path p.unit.code.entry (edges p.unit) j ys) (absent : x ∉ ys) :
    ∃ zs, Path u.code.entry (edges u) j zs ∧ x ∉ zs := by
  induction h with
  | start => exact ⟨[], .start, absent⟩
  | @step i prev j _ m ih =>
    simp only [List.mem_cons, not_or] at absent
    obtain ⟨zs, pre, miss⟩ := ih absent.2
    cases hb : u.code.blocks i with
    | none => simp [edges,unit,change,hb] at m
    | some b =>
      simp only [edges,unit,change,hb,Option.map_some,Option.getD_some,block] at m
      obtain ⟨e, he, rfl⟩ := List.mem_map.mp m
      rcases (p.path hb he).2.2 with old | ⟨z,gone,l,r⟩
      · exact ⟨_, .step pre old, by simp [absent.1,miss]⟩
      · have ne : x ≠ z := fun eq => kept (eq.symm ▸ gone)
        exact ⟨_, .step (.step pre l) r, by simp [ne,absent.1,miss]⟩

theorem preserved (kept : ¬p.hide x) (dom : dominates u x j) : dominates p.unit x j := by
  intro ys h
  apply Classical.byContradiction
  intro absent
  obtain ⟨_,orig,miss⟩ := p.expand kept h absent
  exact miss (dom _ orig)

theorem old_ready (hb : u.code.blocks i = some b) (m : r ∈ reads b.term b.instructions)
    (yes : after (available u i b.params) b.instructions r) :
    after (available p.unit i b.params) b.instructions r := by
  rcases yes with (arg | ⟨x,c,hc,ne,dom,atX⟩) | later
  · exact .inl (.inl arg)
  · refine .inl (.inr ⟨_,p.block c,by simp [unit,change,hc],ne,p.preserved ?_ dom,atX⟩)
    intro gone
    have arg : r ∈ c.params := atX.resolve_right (by simp [p.empty _ gone c hc,written])
    exact ne (p.localUse x gone c hc _ arg i b hb m).symm
  · exact .inr later

theorem ready (h : Valid u) (hb : u.code.blocks i = some b) (m : r ∈ termUses (p.rewrite b.term)) :
    after (available p.unit i b.params) b.instructions r := by
  have before (y) (use : y ∈ termUses b.term) :=
    p.old_ready hb (List.mem_append_right _ use) ((h.uses i b hb).terminal _ use)
  generalize eq : p.rewrite b.term = k at m
  have v := p.view hb
  rw [eq] at v
  generalize orig : b.term = old at v
  cases v with
  | skip => exact before _ (orig.symm ▸ m)
  | @hop a t gone ht fit =>
    rw [Subst.termUses_map] at m
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp m
    have sub : a.target ∈ edges u i := edge_in hb (e := a) (by rw [orig]; exact List.mem_cons_self)
    by_cases arg : x ∈ t.params
    · apply before
      rw [orig]
      exact List.mem_append_right _ (List.mem_flatMap.mpr ⟨a,List.mem_cons_self,(found fit arg).1⟩)
    · simp only [subst,untouched arg]
      have avail := (h.uses _ _ ht).terminal x hx
      rw [p.empty _ gone _ ht, after_nil] at avail
      have prior' : prior u a.target x := avail.resolve_left arg
      rcases across hb sub prior' with (atI | ⟨src,c,hc,ne,dom,atSrc⟩) | localDef
      · exact .inl (.inl atI)
      · refine .inl (.inr ⟨_,p.block c,by simp [unit,change,hc],ne,p.preserved ?_ dom,atSrc⟩)
        intro lost
        have param : x ∈ c.params := atSrc.resolve_right (by simp [p.empty _ lost _ hc,written])
        have eq := p.localUse _ lost _ hc _ param _ t ht (List.mem_append_right _ hx)
        subst src
        rw [ht] at hc; cases hc
        exact arg param
      · exact .inr localDef

theorem declarations : sites p.unit = sites u := by
  simp only [sites, FiniteUnit.rows, unit, change]
  congr 1 <;> apply congrArg (fun f => u.keys.flatMap f) <;> funext pc <;>
    cases u.code.blocks pc <;> simp [block]

theorem valid (h : Valid u) : Valid (Reachable.apply p.unit) := by
  apply SSA.prune_valid
  · rw [declarations]; exact h.unique
  intro i c hc
  obtain ⟨b,hb,rfl⟩ := Option.map_eq_some_iff.mp hc
  have ok : defined b.term b.instructions (available p.unit i b.params) := by
    apply (h.scope hb).restrict
    intro r m absent pre
    exact (p.old_ready hb m (.inl pre)).resolve_right absent
  exact ok.finish fun _ m => p.ready h hb m

#print axioms expand
#print axioms preserved
#print axioms ready
#print axioms declarations
#print axioms valid
end Optimizer.Sir.Execution.Bypass.Plan

namespace Optimizer.Sir.Execution.Bypass.Plan
open SSA
variable {u : FiniteUnit} {i r : Nat} {b t : Block u.code.width}
  {s v l q : Frame u.code.width} {e : Edge} (p : Plan u)

def stable (r : Nat) := ∀ j, p.hide j → ∀ b, u.code.blocks j = some b → r ∉ b.params

def rel (i : Nat) (s : Frame u.code.width) (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ ¬p.hide i ∧ FrameLink p.stable s t

theorem local_read (hb : u.code.blocks i = some b) (m : r ∈ reads b.term b.instructions)
    (outside : ¬p.hide i) : p.stable r := by
  intro j hide c hc use
  exact outside ((p.localUse _ hide _ hc _ use _ _ hb m).symm ▸ hide)

theorem local_term (hb : u.code.blocks i = some b) (m : r ∈ termUses b.term) :
    r ∈ b.params ∨ p.stable r := by
  by_cases arg : r ∈ b.params
  · exact .inl arg
  · right
    intro j hide c hc use
    have eq := p.localUse _ hide _ hc _ use _ _ hb (List.mem_append_right _ m)
    subst j
    rw [hb] at hc
    cases hc
    exact arg use

theorem transfer_world {w : Nat → Nat} {s t a : Frame w} {ps xs : List Nat}
    (tr : transfer s ps xs a = some t) : t.world = a.world := by
  induction ps generalizing xs a with
  | nil => cases xs <;> cases tr; rfl
  | cons p ps ih =>
    cases xs with
    | nil => contradiction
    | cons =>
      simp only [transfer] at tr
      split at tr
      · have ok := ih tr; exact ok
      · contradiction

theorem follows (hb : u.code.blocks i = some b) (clean : p.stays b.term)
    (link : FrameLink p.stable s v) {k : Terminator} (f : Edge → Edge)
    (chosen : choose k v = Sum.map f id (choose b.term s))
    (args : ∀ e ∈ successors b.term, (f e).target = e.target ∧
      e.args.map (val s) = (f e).args.map (val v)) :
    ControlRel p.rel (finish u.code b.term s) (finish u.code k v) := by
  simp only [finish, chosen]
  cases pick : choose b.term s with
  | inr => exact .exit _ link.world
  | inl e =>
    have m := choose_mem pick
    obtain ⟨ht, values⟩ := args _ m
    obtain ⟨dest, hit, fit⟩ := FiniteUnit.target_block hb m
    obtain ⟨_,_,tr1,tr2,post⟩ := link.transfer fit values
    simp only [Sum.map_inl, ht, hit, Option.bind_some, tr1, tr2]
    exact .go ⟨rfl,clean _ m,post.sub (fun _ m => .inr m)⟩

theorem through (gone : p.hide e.target) (ht : u.code.blocks e.target = some t)
    (fit : t.params.map u.code.width = e.args.map u.code.width)
    (link : FrameLink p.stable s v)
    (args : ∀ x ∈ e.args, p.stable x) :
    ∃ l, transfer s t.params e.args s = some l ∧
      ControlRel p.rel (finish u.code t.term l) (finish u.code ((subst fit).term t.term) v) := by
  have same : e.args.map (val s) = e.args.map (val v) :=
    List.map_congr_left (fun _ m => congrArg (Value.mk _) (link.regs _ (args _ m)))
  obtain ⟨a,c,l,r,post⟩ := link.transfer fit same
  have stays' : p.stays t.term := fun _ m bad => (p.jumps _ _ ht _ m bad).2 gone
  have keep : FrameLink p.stable a v := by
    refine ⟨(transfer_world l).trans link.world, ?_⟩
    intro x ready
    have he := Subst.transfer_keeps (ready _ gone _ ht) l
    exact (eq_of_heq (Value.mk.inj he).2).trans (link.regs _ ready)
  refine ⟨_, l, p.follows ht stays' keep (subst fit).edge ?_ ?_⟩
  · rw [mapped fit t.term r, post.chosen (fun _ m => p.local_term ht m)]
  · intro f hf
    refine ⟨rfl,?_⟩
    rw [mapped_values fit r]
    apply List.map_congr_left
    intro x m
    exact congrArg (Value.mk _) (post.regs _ (p.local_term ht
      (List.mem_append_right _ (List.mem_flatMap.mpr ⟨f,hf,m⟩))))

#print axioms local_read
#print axioms local_term
#print axioms transfer_world
#print axioms follows
#print axioms through
end Optimizer.Sir.Execution.Bypass.Plan
