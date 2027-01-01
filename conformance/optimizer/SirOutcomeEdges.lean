import SirBranchFacts
import SirJoinPredicate
import SirOutcomeCode

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
namespace Plan
variable {p : Plan w sg} {pc : Nat} {b : Block w}
variable {k : Terminator} {e : Edge}

def port (k : Terminator) (s : Frame w) : Port :=
  match k with
  | .branch r .. => some (decide ((s.regs r).payload ≠ 0))
  | _ => none

def permits (k : Terminator) (q : Port) (e : Edge) : Prop :=
  match k with
  | .branch _ yes no => (q = some true ∧ e = yes) ∨ (q = some false ∧ e = no)
  | k => q = none ∧ e ∈ successors k

theorem taken (picked : choose k s = .inl e) : permits k (port k s) e := by
  have mem := choose_mem picked
  cases k with
  | branch x yes no =>
    simp only [choose,Sum.inl.injEq] at picked
    subst e
    by_cases zero : (s.regs x).payload = 0
    · exact .inr ⟨congrArg some (decide_eq_false (not_not_intro zero)),if_pos zero⟩
    · exact .inl ⟨congrArg some (decide_eq_true zero),if_neg zero⟩
  | _ => exact ⟨rfl,mem⟩

def route (p : Plan w sg) (ps : List Nat) (pc : Nat) (q : Port) (e : Edge) : Edge :=
  if e.args = [] then e else
  if e.target = p.merge then
    ⟨e.target, remove (dead p.keep ps) (e.args.map (p.remap pc).name) ++ [(p.index pc q).1]⟩
  else (p.remap pc).edge e

def term (p : Plan w sg) (ps : List Nat) (pc : Nat) : Terminator → Terminator
  | .jump e => .jump (p.route ps pc none e)
  | .branch r yes no =>
    .branch ((p.remap pc).name r) (p.route ps pc (some true) yes) (p.route ps pc (some false) no)
  | k => (p.remap pc).term k

theorem select (ps : List Nat) (match₁ : (p.remap pc).Match (p.access pc) (p.clean s) t)
    (ctrl : ∀ r ∈ termUses k, p.access pc r) :
    choose (p.term ps pc k) t =
      Sum.map (p.route ps pc (port k s)) id (choose k s) := by
  cases k with
  | branch r yes no =>
    have eq := Subst.value_congr (fun v => v.payload = 0)
      (match₁.regs r (ctrl r List.mem_cons_self))
    simp only [payload] at eq
    by_cases zero : (s.regs r).payload = 0
    · simp [choose,term,port,zero,eq.mp zero]
    · simp only [choose,term,port,if_neg zero,if_neg (mt eq.mpr zero),decide_eq_true zero,Sum.map_inl]
  | switch r cases fallback =>
    have eq := Subst.value_congr (fun v => v.payload.toNat)
      (match₁.regs r (ctrl r List.mem_cons_self))
    simp only [payload] at eq
    simp [choose,term,Subst.term,eq,route]
  | _ => rfl

#print axioms taken
#print axioms select
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
namespace Plan
variable {p : Plan w sg} {pc : Nat} {b : Block w}
variable {e : Edge} {ps xs : List Nat} {q : Port}

theorem Prepared.visible (h : p.Prepared pc b) (match₁ : (p.remap pc).Match (p.access pc) (p.clean s) t) :
    FrameLink (fun r => p.keep r) s t := by
  refine ⟨match₁.world,?_⟩
  intro r live
  have eq := match₁.regs r (.inl live)
  rw [h.fixed live] at eq
  simp only [val,p.kept s r live] at eq
  exact eq_of_heq (Value.mk.inj eq).2

theorem Prepared.trim (h : p.Prepared pc b) (match₁ : (p.remap pc).Match (p.access pc) (p.clean s) t)
    (mem : e ∈ successors b.term) (fit : ps.map w = e.args.map w) :
    ∃ x y, transfer s ps e.args s = some x ∧ transfer t (remove (dead p.keep ps) ps)
      (remove (dead p.keep ps) (e.args.map (p.remap pc).name)) t = some y ∧
      FrameLink (fun r => p.keep r) x y := by
  refine drop_transfer ?_ (h.visible match₁) (fun _ live => live) fit
  intro r m
  have use := h.usesTerm r (List.mem_append_right _ (List.mem_flatMap.mpr ⟨_,mem,m⟩))
  simpa only [clean_val,adjust,if_neg (h.args e mem r m)] using match₁.regs r use

theorem empty (live : Live) (h : ∀ r ∈ ps, live r) : dead live ps = [] := by
  induction ps with
  | nil => rfl
  | cons x xs ih =>
    simp [dead,h _ List.mem_cons_self,ih (fun r m => h r (List.mem_cons_of_mem _ m))]

theorem Prepared.bypass (h : p.Prepared pc b) (hist : p.history pc s t)
    (mem : e ∈ successors b.term) (fit : ps.map w = e.args.map w)
    (other : e.target ≠ p.merge) (kept : ∀ r ∈ ps, p.keep r)
    (previous : p.zone e.target → p.zone pc) (args : List Nat) (q : Port) :
    ∃ x y, transfer s ps e.args s = some x ∧
      transfer t ps (p.route args pc q e).args t = some y ∧ p.Link e.target x y := by
  obtain ⟨x,y,l,r,keeps⟩ := h.trim hist.1 mem fit
  rw [empty p.keep kept] at r
  have edge : (p.route args pc q e).args = e.args.map (p.remap pc).name := by
    by_cases none : e.args = [] <;> simp [route,other,none,Subst.edge]
  refine ⟨x,y,l,edge.symm ▸ r,keeps,?_⟩
  intro inside
  obtain ⟨i,lt,sel,values⟩ := hist.2.1 (previous inside)
  refine ⟨i,lt,?_,fun z m => ?_⟩
  · have absent : p.selector ∉ ps := fun hit => p.privateSel (kept _ hit)
    exact (Subst.transfer_keeps absent r).trans sel
  · have absent : z ∉ ps := fun hit => p.hidden _ m (kept _ hit)
    unfold flag at *
    rw [clean_val,Subst.transfer_keeps absent l,← clean_val]
    exact values z m

theorem Prepared.enter (h : p.Prepared pc b) (hist : p.history pc s t)
    (mem : e ∈ successors b.term) (fit : ps.map w = e.args.map w)
    (merge : e.target = p.merge) (nonempty : ps ≠ [])
    (removed : p.dropped ⊆ ps)
    (issued : p.index pc q ∈ p.stamps pc) (lt : (p.index pc q).2 < p.n)
    (known : ∀ r ∈ p.dropped, ∀ x, (r,x) ∈ ps.zip e.args →
      p.adjust r (val s x) = ⟨1,Logic.bit (p.truth r (p.index pc q).2)⟩) :
    ∃ x y, transfer s ps e.args s = some x ∧
      transfer t (remove (dead p.keep ps) ps ++ [p.selector]) (p.route ps pc q e).args t =
        some y ∧ p.Link e.target x y := by
  obtain ⟨x,y,l,r,keeps⟩ := h.trim hist.1 mem fit
  obtain ⟨z,tr,tagged,out⟩ := append_transfer (a := fun x => p.keep x)
    r p.privateSel (hist.2.2 _ issued) p.size
  have ne : e.args ≠ [] := by intro bad; simp [bad] at fit; exact nonempty fit
  refine ⟨x,z,l,by simpa [route,merge,ne] using tr,⟨keeps.world.trans out.world,
    fun x live => (keeps.regs x live).trans (out.regs x live)⟩,?_⟩
  intro _
  refine ⟨_,lt,tagged,fun j m => ?_⟩
  obtain ⟨a,pair,eq⟩ := transfer_param l (removed m)
  rw [flag,clean_val,eq]
  exact known j m _ pair

#print axioms Prepared.bypass
#print axioms Prepared.enter
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}

def fact (u : FiniteUnit) (pc x : Nat) (value : Bool) :=
  Predicate.known u (fun _ => true) pc x value

def outcomeBit {n : Nat} (x : Word n) := decide (x.payload ≠ 0)

theorem direction {k : Terminator} (h : Predicate.claims k r f e.target)
    (chosen : choose k s = .inl e) : outcomeBit (s.regs r) = f := by
  let v : Frame u.code.width :=
    {s with regs := fun i => ⟨(s.regs i).payload,0⟩}
  have same : choose k v = choose k s := by cases k <;> rfl
  exact (Predicate.taken h (same.trans chosen) rfl).2

theorem retain_ready (h : Valid u) (read : Copies.Explicit u)
    (hb : u.code.blocks pc = some b) (ok : fact u pc r f) :
    outcomeBit ((body four u.code.signed b.instructions s).2.1.regs r) = outcomeBit (s.regs r) := by
  have clear : r ∉ written b.instructions :=
    fun mem => Schedule.available_fresh h hb mem (.inr (Predicate.earlier h hb ok))
  have explicit : ∀ i ∈ b.instructions, (info i).readsAll = false :=
    fun i m => read i (FiniteUnit.rows_subset hb (fun _ b => b.instructions) m)
  rw [preserves_reg explicit clear]

/-- Branch facts select a raw payload. They never imply an empty mask. -/
theorem exit_ready (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four pc s) (hb : u.code.blocks pc = some b) (ok : fact u pc r f) :
    outcomeBit ((body four u.code.signed b.instructions s).2.1.regs r) = f := by
  rw [retain_ready h read hb ok]
  clear hb
  induction visit with
  | start =>
    obtain ⟨_,_,_,_,_,_,_,gate,inside⟩ := Predicate.known_iff.mp ok
    exact False.elim (gate.not_entry inside)
  | step prev run ih =>
    rw [Subst.value_congr outcomeBit (Subst.transfer_keeps
      (h.fresh_params run.target (Predicate.earlier h run.target ok)) run.move)]
    obtain ⟨marked,src,c,hc,target,mem,test,gate,zone⟩ := Predicate.known_iff.mp ok
    rcases gate.previous zone run.edge with ⟨rfl,eq⟩|already
    · rw [run.found] at hc; cases hc
      rw [← eq] at test
      exact direction test run.choice
    · have earlier : fact u _ r f := Predicate.known_iff.mpr ⟨marked,src,c,hc,target,mem,test,gate,already⟩
      rw [retain_ready h read run.found earlier]
      exact ih earlier

def direct (k : Terminator) (q : Port) (x : Nat) (f : Bool) :=
  match k with
  | .branch c .. => c = x ∧ q = some f
  | _ => False

def evidence (l : Typed.Layout u four) (m : Plane.Certificate u four)
    (pc : Nat) (k : Terminator) (q : Port) (x : Nat) (value raw : Bool) :=
  u.code.width x = 1 ∧
  (l.all.findSome? (Typed.Layout.literal u.code.width x) = some value ∨
    (raw ∨ m.mark x) ∧ (direct k q x value ∨ fact u pc x value))

theorem one {n : Nat} {v : Word n} (size : n = 1) (match₁ : Predicate.Matches f v) :
    Value.mk n v = ⟨1, Logic.bit f⟩ := by
  subst n
  obtain ⟨y,rfl⟩ := Logic.two v match₁.1
  obtain ⟨_,rfl⟩ := match₁
  cases y <;> rfl

theorem adjusted {d n : Nat} {v : Word n} (size : n = 1) (clear : p.raw.contains d ∨ v.mask = 0)
    (value : outcomeBit v = f) : p.adjust d ⟨n,v⟩ = ⟨1,Logic.bit f⟩ := by
  unfold adjust
  split
  · exact one size ⟨rfl,value⟩
  · rename_i outside
    exact one size ⟨clear.resolve_left (mt List.contains_iff_mem.mp outside),value⟩

theorem identified {d : Nat} (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four pc s) (hb : u.code.blocks pc = some b)
    (done : (body four u.code.signed b.instructions s).2.2 = none)
    (mem : r ∈ termUses b.term)
    (ok : evidence l m pc b.term (port b.term (body four u.code.signed b.instructions s).2.1)
        r f (p.raw.contains d)) :
    p.adjust d (val (body four u.code.signed b.instructions s).2.1 r) = ⟨1,Logic.bit f⟩ := by
  have snap := l.snapshot m h read visit hb (List.prefix_refl _) done
  have ready := (h.uses _ _ hb).terminal _ mem
  obtain ⟨size,lit | ⟨marked,outcome⟩⟩ := ok
  · have hit := Typed.Layout.constant ready snap.facts lit
    exact adjusted size (.inr hit.1) hit.2
  · refine adjusted size (marked.imp_right (snap.planes r ready)) ?_
    rcases outcome with branch | earlier
    · generalize (body four u.code.signed b.instructions s).2.1 = t at *
      generalize b.term = k at branch
      cases k with
      | branch =>
        simp only [direct,port,Option.some.injEq] at branch
        exact branch.1 ▸ branch.2
      | _ => contradiction
    · exact exit_ready h read visit hb earlier

#print axioms direction
#print axioms exit_ready
#print axioms identified
end Optimizer.Sir.Execution.OutcomePhi.Plan

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}

/-- Local checks on the original graph. The table entries are justified
    by instructions and edge facts, never by an equivalence assumption. -/
structure Certificate (p : Plan u.code.width u.code.signed)
    (l : Typed.Layout u four) (m : Plane.Certificate u four) : Prop where
  valid : SSA.Valid u
  explicit : Copies.Explicit u
  blocks : ∀ pc b, u.code.blocks pc = some b → p.Prepared pc b
  entry : u.code.entry ≠ p.merge
  initial : ¬p.zone u.code.entry
  nonempty : params u p.merge ≠ []
  removed : p.dropped ⊆ params u p.merge
  kept : ∀ pc, pc ≠ p.merge → ∀ r ∈ params u pc, p.keep r
  previous : ∀ pc b, u.code.blocks pc = some b → ∀ e ∈ successors b.term,
    e.target ≠ p.merge → p.zone e.target → p.zone pc
  stamped : ∀ pc b, u.code.blocks pc = some b →
    ∀ q e, permits b.term q e → e.target = p.merge →
      p.index pc q ∈ p.stamps pc ∧ (p.index pc q).2 < p.n ∧
        ∀ r ∈ p.dropped, ∀ x, (r,x) ∈ (params u p.merge).zip e.args →
          evidence l m pc b.term q x (p.truth r (p.index pc q).2) (p.raw.contains r)

def arguments (p : Plan u.code.width u.code.signed) (pc : Nat) (ps : List Nat) :=
  if pc = p.merge then remove (dead p.keep ps) ps ++ [p.selector] else ps

def block (p : Plan u.code.width u.code.signed) (pc : Nat) (b : Block u.code.width) : Block u.code.width :=
  ⟨p.arguments (u := u) pc b.params,p.code pc b.instructions,p.term (params u p.merge) pc b.term⟩

def transform (u : FiniteUnit) (p : Plan u.code.width u.code.signed) : ExecutionUnit :=
  { u.code with blocks := fun pc => (u.code.blocks pc).map (p.block (u := u) pc) }

theorem target (p : Plan u.code.width u.code.signed) (ps : List Nat) (pc : Nat)
    (q : Port) (e : Edge) : (p.route ps pc q e).target = e.target := by
  simp only [route]
  split
  · rfl
  split <;> rfl

theorem Certificate.across (cert : p.Certificate l m) (hb : u.code.blocks pc = some b)
    (visit : Entered u four pc s)
    (done : (body four u.code.signed b.instructions s).2.2 = none)
    (picked : choose b.term (body four u.code.signed b.instructions s).2.1 = .inl e)
    (hist : p.history pc (body four u.code.signed b.instructions s).2.1 t)
    {c : Block u.code.width} (hc : u.code.blocks e.target = some c)
    (fit : c.params.map u.code.width = e.args.map u.code.width) :
    let v := (body four u.code.signed b.instructions s).2.1
    ∃ x y, transfer v c.params e.args v = some x ∧
      transfer t (p.arguments (u := u) e.target c.params)
        (p.route (params u p.merge) pc (port b.term v) e).args t = some y ∧ p.Link e.target x y := by
  have h := cert.blocks _ _ hb
  have mem := choose_mem picked
  have ps : params u e.target = c.params := by simp [params,hc]
  by_cases eq : e.target = p.merge
  · obtain ⟨issued,lt,proof⟩ := cert.stamped _ _ hb _ _ (taken picked) eq
    rw [eq] at ps
    have removed := cert.removed
    have nonempty := cert.nonempty
    rw [ps] at removed nonempty proof
    simp only [arguments,if_pos eq,ps]
    refine h.enter hist mem fit eq nonempty removed issued lt ?_
    intro r m x pair
    exact identified cert.valid cert.explicit visit hb done (argument_use mem pair) (proof r m x pair)
  · have keep := cert.kept _ eq
    rw [ps] at keep
    simp only [arguments,if_neg eq]
    exact h.bypass hist mem fit eq keep (cert.previous _ _ hb e mem eq) _ _

#print axioms Certificate.across
end Optimizer.Sir.Execution.OutcomePhi.Plan

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}

def rel (p : Plan u.code.width u.code.signed) (four : Bool)
    (pc : Nat) (s : Frame u.code.width) (dst : Nat) (t : Frame u.code.width) :=
  pc = dst ∧ Entered u four pc s ∧ p.Link pc s t

theorem Certificate.signature_eq (cert : p.Certificate l m) :
    signature (transform u p) = signature u.code := by
  obtain ⟨b,hb⟩ := u.entry_block
  simp [signature,transform,hb,block,arguments,cert.entry]

theorem Certificate.finish (cert : p.Certificate l m) (hb : u.code.blocks pc = some b)
    (visit : Entered u four pc s)
    (done : (body four u.code.signed b.instructions s).2.2 = none)
    (hist : p.history pc (body four u.code.signed b.instructions s).2.1 t) :
    ControlRel (p.rel (u := u) four)
      (Execution.finish u.code b.term (body four u.code.signed b.instructions s).2.1)
      (Execution.finish (transform u p) (p.term (params u p.merge) pc b.term) t) := by
  have ctrl := (cert.blocks _ _ hb).usesTerm
  simp only [Execution.finish,transform,select _ hist.1 ctrl]
  cases picked : choose b.term (body four u.code.signed b.instructions s).2.1 with
  | inr => exact .exit _ hist.1.world
  | inl e =>
    obtain ⟨c,hc,fit⟩ := FiniteUnit.target_block hb (choose_mem picked)
    obtain ⟨x,y,tr₁,tr₂,state⟩ := cert.across hb visit done picked hist hc fit
    simp only [Sum.map_inl,target,hc,Option.map_some,Option.bind_some,block,tr₁,tr₂]
    exact .go ⟨rfl,.step visit ⟨b,c,hb,hc,done,picked,tr₁⟩,state⟩

theorem Certificate.unit_sound (cert : p.Certificate l m) :
    Related (lower four u.code) (lower four (transform u p)) := by
  refine ⟨p.rel (u := u) four, cert.signature_eq.symm, ?_, ?_⟩
  · rintro mem _ rfl seed
    exact ⟨rfl,.start mem seed,FrameLink.refl _ _,fun hz => False.elim (cert.initial hz)⟩
  rintro pc s _ t ⟨rfl,visit,link⟩
  simp only [lower,transform]
  cases hb : u.code.blocks pc with
  | none =>
    simp only [Option.map_none,link.visible.world]
    exact ⟨trivial,.exit _ rfl⟩
  | some b =>
    obtain ⟨events,stop,world,progress⟩ := (cert.blocks _ _ hb).code_ok link four
    refine ⟨events,?_⟩
    simp only [Option.map_some,block,← stop]
    cases status : (body four u.code.signed b.instructions s).2.2 with
    | none => exact cert.finish hb visit status (progress status)
    | some => exact .exit _ world

#print axioms Certificate.signature_eq
#print axioms Certificate.finish
#print axioms Certificate.unit_sound
end Optimizer.Sir.Execution.OutcomePhi.Plan
