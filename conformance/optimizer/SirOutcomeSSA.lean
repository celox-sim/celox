import SirJumps
import SirOutcomeEdges
import SirSelection

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}
variable {k : Terminator} {ps : List Nat}

theorem original (p : Plan u.code.width u.code.signed) {out : Edge}
    (mem : out ∈ successors (p.term ps pc k)) :
    ∃ q e, permits k q e ∧ e ∈ successors k ∧ out = p.route ps pc q e := by
  cases k with
  | jump e =>
    exact ⟨none,e,⟨rfl,List.mem_cons_self⟩,List.mem_cons_self,List.mem_singleton.mp mem⟩
  | branch r yes no =>
    rcases List.mem_cons.mp mem with eq|tail
    · exact ⟨some true,yes,.inl ⟨rfl,rfl⟩,List.mem_cons_self,eq⟩
    · exact ⟨some false,no,.inr ⟨rfl,rfl⟩,by simp [successors],List.mem_singleton.mp tail⟩
  | switch r cs dst =>
    have prev : out ∈ successors (.switch r cs dst) := mem
    have empty : out.args = [] := by
      rcases List.mem_cons.mp prev with rfl | m
      · rfl
      obtain ⟨_,_,rfl⟩ := List.mem_map.mp m
      rfl
    exact ⟨none,out,⟨rfl,prev⟩,prev,by simp [route,empty]⟩
  | ret | error => contradiction

theorem Certificate.fit (cert : p.Certificate l m)
    (hb : u.code.blocks pc = some b)
    (port : permits b.term q e) {c : Block u.code.width}
    (hc : u.code.blocks e.target = some c)
    (fit : c.params.map u.code.width = e.args.map u.code.width) :
    (p.arguments (u := u) e.target c.params).map u.code.width =
      (p.route (params u p.merge) pc q e).args.map u.code.width := by
  have same : (e.args.map (p.remap pc).name).map u.code.width = e.args.map u.code.width := by
    simp [List.map_map,Function.comp_def,Subst.width]
  by_cases eq : e.target = p.merge
  · have ps : params u p.merge = c.params := by simp [params,← eq,hc]
    have ne : e.args ≠ [] := by
      intro empty
      simp [empty] at fit
      exact cert.nonempty (ps.trans fit)
    obtain ⟨issued,_,_⟩ := cert.stamped _ _ hb _ _ port eq
    have width := ((cert.blocks _ _ hb).slots _ issued).1
    simp only [route,if_neg ne,if_pos eq,arguments,ps,List.map_append,List.map_cons,
      List.map_nil,p.size,width]
    rw [remove_widths p.keep (fit.trans same.symm)]
  · by_cases none : e.args = []
    · simpa only [arguments,route,if_neg eq,if_pos none] using fit
    · simpa only [arguments,route,if_neg eq,if_neg none,Subst.edge] using fit.trans same.symm

theorem Certificate.cfg (cert : p.Certificate l m) : validCFG (transform u p) := by
  apply FiniteUnit.valid_of_blocks
  · obtain ⟨b,hb⟩ := u.entry_block
    exact ⟨p.block (u := u) u.code.entry b,by simp [transform,hb]⟩
  intro pc b hb out mem
  obtain ⟨src,found,rfl⟩ := Option.map_eq_some_iff.mp hb
  obtain ⟨q,e,port,prev,rfl⟩ := original (u := u) p (k := src.term) (pc := pc)
    (ps := params u p.merge) mem
  obtain ⟨c,hc,fit⟩ := FiniteUnit.target_block found prev
  exact ⟨p.block (u := u) e.target c,by simp [target,transform,hc],cert.fit found port hc fit⟩

def Certificate.unit (cert : p.Certificate l m) : FiniteUnit where
  code := transform u p
  keys := u.keys
  covers := by
    intro i b hb
    obtain ⟨src,h,_⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ h
  valid := cert.cfg

theorem Certificate.edges_eq (cert : p.Certificate l m) : edges cert.unit = edges u := by
  funext i
  simp only [edges,unit,transform]
  cases hb : u.code.blocks i with
  | none => rfl
  | some b =>
    simp only [Option.map_some,Option.getD_some,block]
    cases b.term <;> simp [term,Subst.term,successors,target]

#print axioms Certificate.cfg
#print axioms Certificate.edges_eq
end Optimizer.Sir.Execution.OutcomePhi.Plan

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
variable {ids js : List Nat} {xs : Code w} {last : Nat}

theorem pair_defined (live : a src) (sense : Bool) (j : Nat) :
    defined .ret (pair w src tmp dst sense j) a := by
  simp [defined,pair,literal,compare,Alu.binary,required,info,pureDef,
    termUses,Projected.controlUses,successors,live]

theorem extend_defs (gen : extendCode w src prev js ids = some (xs,last))
    (sel : a src) (havePrev : a prev) :
    defined .ret xs a ∧ (last = prev ∨ last ∈ written xs) ∧ written xs = ids := by
  induction js generalizing prev ids xs a with
  | nil =>
    cases ids with
    | cons => contradiction
    | nil =>
      cases gen
      exact ⟨by simp [defined,termUses,Projected.controlUses,successors],.inl rfl,rfl⟩
  | cons j js ih =>
    match ids with
    | tmp::eq::dst::rest =>
      simp [extendCode] at gen
      obtain ⟨ys,k,tail⟩ : ∃ ys k, extendCode w src dst js rest = some (ys,k) := by
        cases got : extendCode w src dst js rest with
        | none => rw [got] at gen; contradiction
        | some v => exact ⟨_,_,rfl⟩
      rw [tail] at gen
      cases gen
      let front := pair w src tmp eq true j
      have reach : after (after a front) [combine w prev eq dst] dst := .inr (by
        simp [written,combine,Alu.binary,info,pureDef])
      obtain ⟨done,hit,writes⟩ := ih tail (.inl (.inl sel)) reach
      have first : defined .ret [combine w prev eq dst] (after a front) := by
        simp [defined,required,combine,Alu.binary,info,pureDef,termUses,Projected.controlUses,
          successors,after,written,front,pair,literal,compare,havePrev]
      refine ⟨(pair_defined sel _ _).append (first.append done),?_,?_⟩
      · right
        rw [written_append]
        apply List.mem_append_right
        rw [show combine w prev eq dst :: ys = [combine w prev eq dst] ++ ys from rfl,written_append]
        exact List.mem_append.mpr (hit.imp_left (by rintro rfl; exact List.mem_cons_self))
      · rw [written_append,show combine w prev eq dst :: ys = [combine w prev eq dst] ++ ys from rfl,
          written_append,writes]
        rfl
    | [] | [_] | [_,_] => contradiction

theorem emitted (c : Column w sg src n truth) (sel : a src) :
    defined .ret c.code a ∧ c.result ∈ written c.code ∧ written c.code = c.ids := by
  have h := c.gen
  generalize c.ids = ids, c.code = xs, c.result = last at *
  unfold emit at h
  generalize (build n (truth c.param)).start = t at h
  cases t with
  | none => contradiction
  | some plan =>
    obtain ⟨b,k,ks⟩ := plan
    match ids with
    | tmp::eq::rest =>
      simp at h
      obtain ⟨ys,d,gen⟩ : ∃ ys d, extendCode w src eq ks rest = some (ys,d) := by
        cases got : extendCode w src eq ks rest with
        | none => rw [got] at h; contradiction
        | some v => exact ⟨_,_,rfl⟩
      rw [gen] at h
      cases h
      have ready : after (fun r => r = src) (pair w src tmp eq b k) eq :=
        .inr (by simp [written,pair,literal,compare,Alu.binary,info,pureDef])
      obtain ⟨done,hit,writes⟩ := extend_defs gen (.inl sel)
        (after.mono (by rintro _ rfl; exact sel) ready)
      refine ⟨(pair_defined sel _ _).append done,?_,by rw [written_append,writes]; rfl⟩
      rw [written_append]
      rcases hit with rfl | m
      · exact List.mem_append_left _ (by simp [written,pair,literal,compare,Alu.binary,info,pureDef])
      · exact List.mem_append_right _ m
    | [] | [_] => contradiction

#print axioms extend_defs
#print axioms emitted
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
variable {cs : List (Column w sg src n truth)}

theorem local_defs (sel : cs ≠ [] → a src) :
    defined .ret (cs.flatMap Column.code) a ∧
    written (cs.flatMap Column.code) = cs.flatMap Column.ids ∧
    ∀ r ∈ names cs, lookup cs r ∈ written (cs.flatMap Column.code) := by
  induction cs generalizing a with
  | nil => exact ⟨by simp [defined,termUses,Projected.controlUses,successors], rfl, by simp [names]⟩
  | cons c cs ih =>
    have ready := sel (by simp)
    obtain ⟨check,mem,built⟩ := emitted c ready
    obtain ⟨later,defs,outputs⟩ := ih (a := after a c.code) (fun _ => .inl ready)
    rw [List.flatMap_cons, written_append]
    refine ⟨check.append later, by rw [built,defs]; rfl, ?_⟩
    intro r m
    rw [lookup]
    split
    · exact List.mem_append_left _ mem
    · rename_i ne
      exact List.mem_append_right _ (outputs r ((List.mem_cons.mp m).resolve_left ne))

namespace Plan
variable (p : Plan w sg)

def generated (pc : Nat) :=
  (if pc = p.merge then [p.selector] else []) ++
    (p.columns pc).flatMap Column.ids ++ (p.stamps pc).map Prod.fst

theorem fresh_defs (pc : Nat) : written (p.rebuild pc) = (p.columns pc).flatMap Column.ids :=
  (local_defs (cs := p.columns pc) (a := fun _ => True) fun _ => trivial).2.1

theorem tags (xs : List Stamp) : written (issue (w := w) xs) = xs.map Prod.fst := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    change x.1 :: written (issue (w := w) xs) = _
    rw [ih]
    rfl

theorem stamp_defs (xs : List Stamp) : defined .ret (issue (w := w) xs) a := by
  induction xs generalizing a with
  | nil => simp [issue,defined,termUses,Projected.controlUses,successors]
  | cons x xs ih => exact ⟨by simp [required,literal,info,pureDef],ih⟩

variable {u : FiniteUnit} {pc : Nat} {four : Bool} {b : Block u.code.width}
    {p : Plan u.code.width u.code.signed}
    {l : Typed.Layout u four} {m : Plane.Certificate u four}

theorem Certificate.found (cert : p.Certificate l m) (hb : u.code.blocks pc = some b) :
    cert.unit.code.blocks pc = some (p.block (u := u) pc b) := by
  simp [unit,transform,hb]

theorem Certificate.dom (cert : p.Certificate l m) (inside : p.zone pc)
    (ne : p.merge ≠ pc) : dominates u p.merge pc := by
  intro path steps
  induction steps with
  | start => exact False.elim (cert.initial inside)
  | @step i path dst past edge ih =>
    by_cases eq : p.merge = i
    · exact List.mem_cons.mpr (.inl eq)
    apply List.mem_cons_of_mem
    apply ih _ eq
    cases hb : u.code.blocks i with
    | none => simp [edges,hb] at edge
    | some b =>
      simp only [edges,hb,Option.map_some,Option.getD_some] at edge
      obtain ⟨e,mem,rfl⟩ := List.mem_map.mp edge
      exact cert.previous _ _ hb _ mem ne.symm inside

theorem Certificate.dominates (cert : p.Certificate l m) {i : Nat}
    (h : SSA.dominates u i pc) : SSA.dominates cert.unit i pc := by
  unfold SSA.dominates
  rw [cert.edges_eq]
  exact h

theorem Certificate.present (cert : p.Certificate l m)
    (inside : p.zone pc) :
    available cert.unit pc (p.arguments (u := u) pc b.params) p.selector := by
  by_cases eq : p.merge = pc
  · exact .inl (by simp [arguments,eq])
  · obtain ⟨c,hc⟩ : ∃ c, u.code.blocks p.merge = some c := by
      cases hm : u.code.blocks p.merge with
      | none => exact False.elim (cert.nonempty (by simp [params,hm]))
      | some c => exact ⟨_,rfl⟩
    exact .inr ⟨_,_,cert.found hc,eq,cert.dominates (cert.dom inside eq),.inl (by simp [block,arguments])⟩

#print axioms fresh_defs
#print axioms Certificate.dom
#print axioms Certificate.present
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}

/-- Unique allocations are a condition on the original register file
    and the fresh reservations, independent of the transformed code. -/
def Allocated (u : FiniteUnit) (p : Plan u.code.width u.code.signed) :=
  (u.keys.flatMap (fun i => owned u i ++ p.generated i)).Nodup

theorem parameter {ps : List Nat} (mem : r ∈ ps) (live : p.keep r) (i : Nat) :
    r ∈ p.arguments (u := u) i ps := by
  unfold arguments
  split
  · rw [remove_params]
    exact List.mem_append_left _ (List.mem_filter.mpr ⟨mem,live⟩)
  · exact mem

theorem Certificate.safe (cert : p.Certificate l m) (live : p.keep r)
    {ps : List Nat} (mem : available u pc ps r) :
    available cert.unit pc (p.arguments (u := u) pc ps) r := by
  rcases mem with param|⟨i,t,hb,ne,dom,arg | defn⟩
  · exact .inl (parameter (u := u) param live pc)
  · exact .inr ⟨i,_,cert.found hb,ne,cert.dominates dom,.inl (parameter (u := u) arg live i)⟩
  · refine .inr ⟨i,_,cert.found hb,ne,cert.dominates dom,.inr ?_⟩
    change r ∈ written (p.code i t.instructions)
    rw [code,written_append,written_append,Subst.written_map]
    exact List.mem_append_left _ (List.mem_append_right _ defn)

theorem Certificate.names (cert : p.Certificate l m) (hb : u.code.blocks pc = some b) :
    (owned cert.unit pc).Perm
      ((if pc = p.merge then b.params.filter p.keep else b.params) ++
        written b.instructions ++ p.generated pc) := by
  rw [at_block (cert.found hb)]
  have args : p.arguments (u := u) pc b.params =
      (if pc = p.merge then b.params.filter p.keep else b.params) ++
        (if pc = p.merge then [p.selector] else []) := by
    by_cases e : pc = p.merge <;> simp [arguments,e,remove_params]
  change (decls (p.block (u := u) pc b)).Perm _
  simp only [decls,block,args,code,written_append,Subst.written_map,fresh_defs,tags,generated]
  simp only [List.append_assoc]
  apply List.Perm.append_left
  simpa only [List.append_assoc] using
    (List.perm_append_comm (l₁ := (if pc = p.merge then [p.selector] else []) ++
      (p.columns pc).flatMap Column.ids) (l₂ := written b.instructions)).append_right
        ((p.stamps pc).map Prod.fst)

theorem Certificate.unique (cert : p.Certificate l m) (fresh : Allocated u p) :
    (sites cert.unit).Nodup := by
  let old (i : Nat) := owned u i ++ p.generated i
  have sub (i : Nat) : ∃ row, (owned cert.unit i).Perm row ∧ row.Sublist (old i) := by
    cases hb : u.code.blocks i with
    | none => exact ⟨[],by simp [owned,unit,transform,hb],List.nil_sublist _⟩
    | some b =>
      refine ⟨_,cert.names hb,?_⟩
      unfold old
      rw [at_block hb,decls]
      apply List.Sublist.append_right
      apply List.Sublist.append_right
      split
      · exact List.filter_sublist
      · exact List.Sublist.refl _
  apply (owned_perm _).nodup_iff.mpr
  change (u.keys.flatMap (owned cert.unit)).Nodup
  change (u.keys.flatMap old).Nodup at fresh
  obtain ⟨localRows,distinct⟩ := List.pairwise_flatMap.mp fresh
  apply List.pairwise_flatMap.mpr
  constructor
  · intro i hit
    obtain ⟨_,perm,le⟩ := sub i
    exact perm.nodup_iff.mpr ((localRows i hit).sublist le)
  · apply List.Pairwise.imp _ distinct
    intro i j ne a hi b hj
    obtain ⟨_,pi,si⟩ := sub i
    obtain ⟨_,pj,sj⟩ := sub j
    exact ne a (si.subset (pi.mem_iff.mp hi)) b (sj.subset (pj.mem_iff.mp hj))

#print axioms Certificate.safe
#print axioms Certificate.unique
end Optimizer.Sir.Execution.OutcomePhi.Plan

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
namespace Plan
variable {p : Plan w sg} {pc : Nat} {b : Block w}

theorem remapped {k : Terminator} {xs : Code w} {old now : SSA.Set}
    (uses : defined k xs old) (access : defined k xs a)
    {f : Subst w sg} (ready : ∀ r, old r → a r → now (f.name r)) (stable : f.Stable xs) :
    defined (f.term k) (xs.map f.inst) now := by
  induction xs generalizing old a now with
  | nil =>
    intro r m
    rw [f.termUses_map] at m
    obtain ⟨v,mem,rfl⟩ := List.mem_map.mp m
    exact ready _ (uses v mem) (access v mem)
  | cons i xs ih =>
    rw [List.map_cons,defined,f.dst]
    constructor
    · intro r m
      rw [f.uses] at m
      obtain ⟨v,mem,rfl⟩ := List.mem_map.mp m
      exact ready _ (uses.1 v mem) (access.1 v mem)
    refine ih uses.2 access.2 ?_ ?_
    · intro x prev known
      by_cases dst : (info i).dst = some x
      · have fixed := stable x (List.mem_filterMap.mpr ⟨i,List.mem_cons_self,dst⟩) x
        exact .inr ((fixed.mpr rfl).symm ▸ dst)
      · exact .inl (ready x (prev.resolve_right dst) (known.resolve_right dst))
    · intro d m
      obtain ⟨j,mem,h⟩ := List.mem_filterMap.mp m
      exact stable d (List.mem_filterMap.mpr ⟨j,List.mem_cons_of_mem _ mem,h⟩)

theorem subset {positions ys : List Nat} : remove positions ys ⊆ ys := by
  induction positions with
  | nil => exact List.Subset.refl _
  | cons i ps ih =>
    exact (List.eraseIdx_sublist (k := i) (l := remove ps ys)).subset.trans ih

theorem controller (ps : List Nat) (pc : Nat) (p : Plan w sg) (k : Terminator) :
    Projected.controlUses (p.term ps pc k) = Projected.controlUses ((p.remap pc).term k) := by
  cases k <;> rfl

variable {u : FiniteUnit} {b : Block u.code.width} {p : Plan u.code.width u.code.signed}
    {l : Typed.Layout u four} {m : Plane.Certificate u four}

theorem Certificate.terminal (cert : p.Certificate l m) (hb : u.code.blocks pc = some b)
    (live : ∀ r ∈ termUses ((p.remap pc).term b.term), a r)
    (value : r ∈ termUses (p.term (params u p.merge) pc b.term)) :
    after a (issue (w := u.code.width) (p.stamps pc)) r := by
  rcases List.mem_append.mp value with control | args
  · rw [controller] at control
    exact .inl (live _ (List.mem_append_left _ control))
  obtain ⟨out,mem,hit⟩ := List.mem_flatMap.mp args
  obtain ⟨q,e,valid,edge,rfl⟩ := original (u := u) p (pc := pc)
    (ps := params u p.merge) (k := b.term) mem
  have fromArgs : r ∈ e.args.map (p.remap pc).name → a r := by
    intro source
    exact live r (List.mem_append_right _ (List.mem_flatMap.mpr ⟨(p.remap pc).edge e,
      (p.remap pc).successors_term _ ▸ List.mem_map_of_mem edge,source⟩))
  unfold route at hit
  split at hit
  · rename_i none; rw [none] at hit; contradiction
  split at hit
  · rename_i eq
    rcases List.mem_append.mp hit with prev|new
    · exact .inl (fromArgs (subset prev))
    · obtain rfl := List.mem_singleton.mp new
      exact .inr (by rw [tags]; exact List.mem_map_of_mem (cert.stamped pc b hb q e valid eq).1)
  · exact .inl (fromArgs hit)

#print axioms remapped
#print axioms Certificate.terminal
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}

theorem Certificate.defined (cert : p.Certificate l m) (hb : u.code.blocks pc = some b) :
    let out := p.block (u := u) pc b
    SSA.defined out.term out.instructions (available cert.unit pc out.params) := by
  have h := cert.blocks _ _ hb
  let start := available cert.unit pc (p.arguments (u := u) pc b.params)
  have sel : p.columns pc ≠ [] → start p.selector :=
    fun used => cert.present (h.whereUsed used)
  obtain ⟨beg,_,good⟩ := local_defs sel
  let ready := after start (p.rebuild pc)
  have map : ∀ r, available u pc b.params r → p.access pc r → ready ((p.remap pc).name r) := by
    rintro r live (same|new)
    · rw [h.fixed same]
      exact .inl (cert.safe same live)
    · exact .inr (good r new)
  have core := remapped (cert.valid.uses _ _ hb) h.defined map h.stable
  unfold block
  simp only [code,List.append_assoc]
  apply beg.append
  apply core.append
  apply (stamp_defs _).finish
  exact fun _ m => cert.terminal hb core.terminal m

theorem Certificate.valid_out (cert : p.Certificate l m) (fresh : Allocated u p) :
    Valid cert.unit := by
  refine ⟨?_,cert.unique fresh,?_⟩
  · rw [cert.edges_eq]
    exact cert.valid.reachable
  · intro i b found
    simp only [unit,transform,Option.map_eq_some_iff] at found
    obtain ⟨src,hb,rfl⟩ := found
    exact cert.defined hb

/-- One certified plan preserves the value of every externally visible
    object, including if a call stops in the middle of a rewritten block.
    Later optimizations can use the output SSA invariant. -/
theorem Certificate.correct (cert : p.Certificate l m) (fresh : Allocated u p) :
    Valid cert.unit ∧ signature u.code = signature cert.unit.code ∧
      Related (lower four u.code) (lower four cert.unit.code) :=
  ⟨cert.valid_out fresh,cert.signature_eq.symm,cert.unit_sound⟩

#print axioms Certificate.defined
#print axioms Certificate.valid_out
#print axioms Certificate.correct
end Optimizer.Sir.Execution.OutcomePhi.Plan

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA

structure Step (u : FiniteUnit) (four : Bool) where
  plan : Plan u.code.width u.code.signed
  layout : Typed.Layout u four
  clean : Plane.Certificate u four
  certificate : plan.Certificate layout clean
  fresh : Plan.Allocated u plan

variable {u : FiniteUnit} {four : Bool}

/-- The profitability heuristic may choose to leave any unit alone.
    Each selected merge is checked in the graph in which it is applied. -/
def optimize (u : FiniteUnit) : Option (Step u four) → FiniteUnit
  | none => u
  | some step => step.certificate.unit

theorem valid (h : Valid u) (edit : Option (Step u four)) : Valid (optimize u edit) := by
  cases edit with
  | none => exact h
  | some step => exact step.certificate.valid_out step.fresh

theorem sound (edit : Option (Step u four)) :
    Related (lower four u.code) (lower four (optimize u edit).code) := by
  cases edit with
  | none => exact Related.refl _
  | some step => exact step.certificate.unit_sound

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → FiniteUnit)
    (edits : ∀ a, Option (Step (units a) four)) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).code)
      (roots.map fun a => (optimize (units a) (edits a)).code) :=
  equivalent_of_units roots _ _ four view (fun a => sound (edits a))

#print axioms valid
#print axioms all_inputs
end Optimizer.Sir.Execution.OutcomePhi
