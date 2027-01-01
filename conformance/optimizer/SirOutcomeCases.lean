import SirJoinPredicate
import SirOutcomeSSA

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}
variable {truth : Nat → Nat → Bool} {r : Nat}
variable {ds ns : List Nat} {cs : List (Column w sg src n truth)} {f : Nat → Bool}

def slots (w : Nat → Nat) : (Nat → Bool) → List Nat → List Nat → Bool
  | _, [], [] => true
  | f, n::ns, d::ds => !f d && w d == n && slots w (fun r => f r || r == d) ns ds
  | _, _, _ => false

theorem slots_sound (check : slots w f ns ds) : Fresh.Slots w (fun r => f r) ns ds := by
  induction ns generalizing ds f with
  | nil =>
    cases ds
    · exact .nil _
    · contradiction
  | cons n ns ih =>
    cases ds with
    | nil => contradiction
    | cons d ds =>
      simp only [slots,Bool.and_eq_true,Bool.not_eq_true',beq_iff_eq] at check
      obtain ⟨⟨no,size⟩,tail⟩ := check
      refine .cons (by simp [no]) size ?_
      exact (ih tail).restrict (by intro r; simp)

def built : (Nat → Bool) → List (Column w sg src n truth) → Bool
  | _, [] => true
  | f, c::cs =>
    slots w f (widths n (build n (truth c.param))) c.ids && !f c.result &&
      built (fun r => f r || r == c.result) cs

theorem checked (test : built f cs) : Ready w sg src n truth (fun r => f r) cs := by
  induction cs generalizing f with
  | nil => exact .nil _
  | cons c cs ih =>
    simp only [built,Bool.and_eq_true,Bool.not_eq_true'] at test
    obtain ⟨⟨check,no⟩,tail⟩ := test
    refine .cons (slots_sound check) (by simp [no]) ?_
    have eq : add (fun r => f r) c.result = fun r => (f r || r == c.result) = true := by
      funext r; simp [add]
    rw [eq]
    exact ih tail

namespace Plan
variable (p : Plan w sg) {pc : Nat} {b : Block w}

def occupied (r : Nat) := p.keep r || p.dropped.contains r || r == p.selector

def localCheck (pc : Nat) (b : Block w) :=
  (names (p.columns pc)).all (p.dropped.contains ·) &&
  ((p.columns pc).isEmpty || p.zone pc) &&
  built p.occupied (p.columns pc) &&
  SSA.uses b.term b.instructions (fun r => p.keep r || (names (p.columns pc)).contains r) &&
  b.instructions.all (fun i => !(info i).readsAll) &&
  SSA.uses .ret b.instructions (fun r => !p.raw.contains r) &&
  Projected.phiControl (successors b.term) (fun e => e.args.all fun r => !p.raw.contains r) &&
  (written b.instructions).all p.keep &&
  decide ((p.stamps pc).map Prod.fst).Nodup &&
  (p.stamps pc).all fun x =>
    w x.1 == width p.n && x.1 != p.selector && !p.keep x.1 &&
      (names (p.columns pc)).all fun r => (p.remap pc).name r != x.1

theorem prepared (ok : p.localCheck pc b) : p.Prepared pc b := by
  simp only [localCheck,Projected.phi_control,Bool.and_eq_true,List.all_eq_true,List.contains_iff_mem,
    Bool.or_eq_true,List.isEmpty_iff,Bool.not_eq_true',decide_eq_true_eq,
    beq_iff_eq,bne_iff_ne] at ok
  obtain ⟨⟨⟨⟨⟨⟨⟨⟨⟨uses,whereUsed⟩,fresh⟩,legal⟩,read⟩,body⟩,args⟩,retained⟩,distinct⟩,last⟩ := ok
  refine ⟨fun _ m => uses _ m,whereUsed.resolve_left,?_,?_,read,?_,?_,retained,distinct,?_⟩
  · have cover : p.reserved = fun r => p.occupied r = true := by
      funext x; simp [reserved,occupied,or_assoc]
    rw [cover]
    exact checked fresh
  · exact (SSA.uses_iff _ _ _ _ (by intro x; simp [access])).mp legal
  · exact (SSA.uses_iff _ _ _ _ (by intro x; simp)).mp body
  · simpa using args
  · intro x m
    obtain ⟨⟨⟨size,free⟩,no⟩,otherNames⟩ := last x m
    refine ⟨size,free,fun r hit => ?_⟩
    by_cases mem : r ∈ names (p.columns pc)
    · exact otherNames _ mem
    · have live := hit.resolve_right mem
      have fixed : (p.remap pc).name r = r := other mem
      rw [fixed]
      rintro rfl
      simp [live] at no

#print axioms checked
#print axioms prepared
end Plan
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi.Plan
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc r : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {e : Edge} {q : Port} {f : Bool}
  {p : Plan u.code.width u.code.signed}
  {l : Typed.Layout u four} {m : Plane.Certificate u four}

def branch (k : Terminator) (q : Port) (x : Nat) (f : Bool) : Bool :=
  match k with
  | .branch c .. => c == x && q == some f
  | _ => false

def supports (l : Typed.Layout u four) (m : Plane.Certificate u four)
    (pc : Nat) (k : Terminator) (q : Port) (x : Nat) (value raw : Bool) :=
  u.code.width x == 1 &&
  (l.all.findSome? (Typed.Layout.literal u.code.width x) == some value ||
    (Projected.phiEligible raw (m.mark x) && (branch k q x value || fact u pc x value)))

theorem supports_iff {k : Terminator} {raw : Bool} : supports l m pc k q r f raw ↔ evidence l m pc k q r f raw := by
  cases k <;> simp [supports,Projected.phi_eligible,evidence,direct,branch]

def ports : Terminator → List (Port × Edge)
  | .branch _ yes no => [(some true,yes),(some false,no)]
  | k => (successors k).map (fun e => (none,e))

theorem recorded {k : Terminator} (h : permits k q e) : (q,e) ∈ ports k := by
  cases k with
  | branch => simpa [ports,permits] using h
  | _ => exact List.mem_map.mpr ⟨e,h.2,Prod.ext h.1.symm rfl⟩

def edgeCheck (p : Plan u.code.width u.code.signed) (l : Typed.Layout u four)
    (m : Plane.Certificate u four) (pc : Nat) (b : Block u.code.width) (q : Port) (e : Edge) :=
  let stamp := p.index pc q
  e.target != p.merge || ((p.stamps pc).contains stamp && stamp.2 < p.n &&
    ((params u p.merge).zip e.args).all fun pair =>
      !p.dropped.contains pair.1 || supports l m pc b.term q pair.2 (p.truth pair.1 stamp.2) (p.raw.contains pair.1))

def row (p : Plan u.code.width u.code.signed) (l : Typed.Layout u four)
    (m : Plane.Certificate u four) (pc : Nat) (b : Block u.code.width) :=
  p.localCheck pc b &&
    (pc == p.merge || b.params.all p.keep) &&
    (successors b.term).all (fun e => e.target == p.merge || !p.zone e.target || p.zone pc) &&
    (ports b.term).all fun pair => p.edgeCheck l m pc b pair.1 pair.2

def check (p : Plan u.code.width u.code.signed) (l : Typed.Layout u four)
    (m : Plane.Certificate u four) :=
  SSA.check u && u.code.entry != p.merge && !p.zone u.code.entry &&
    !(params u p.merge).isEmpty && p.dropped.all ((params u p.merge).contains ·) &&
    (u.rows fun i b => [p.row l m i b]).all id

theorem check_sound (ok : p.check l m) : p.Certificate l m := by
  simp only [check,Bool.and_eq_true,bne_iff_ne,Bool.not_eq_true',List.isEmpty_eq_false_iff,
    List.all_eq_true,List.contains_iff_mem] at ok
  obtain ⟨⟨⟨⟨⟨valid,entry⟩,initial⟩,nonempty⟩,removed⟩,rows⟩ := ok
  have proved (i b) (hb : u.code.blocks i = some b) : p.row l m i b :=
    rows _ (FiniteUnit.rows_subset hb _ List.mem_cons_self)
  simp only [row,Bool.and_eq_true,Bool.or_eq_true,beq_iff_eq,
    List.all_eq_true,Bool.not_eq_true'] at proved
  have localOk (i b) (hb : u.code.blocks i = some b) := p.prepared (proved i b hb).1.1.1
  refine ⟨check_iff.mp valid,?_,localOk,entry,by simp [initial],nonempty,
    fun _ mem => removed _ mem,?_,?_,?_⟩
  · intro t mem
    obtain ⟨i,b,hb,m⟩ := FiniteUnit.mem_rows.mp mem
    exact (localOk i b hb).explicit t m
  · intro i ne x mem
    cases hb : u.code.blocks i with
    | none => simp [params,hb] at mem
    | some b =>
      simp only [params,hb,Option.map_some,Option.getD_some] at mem
      exact ((proved i b hb).1.1.2.resolve_left ne) _ mem
  · intro i b hb e mem ne inside
    exact ((proved i b hb).1.2 e mem).resolve_left (by simp [ne,inside])
  · intro i b hb q e permitted eq
    have yes := (proved i b hb).2 (q,e) (recorded permitted)
    simp only [edgeCheck,eq,bne_self_eq_false,Bool.false_or,Bool.and_eq_true,
      List.contains_iff_mem,decide_eq_true_eq,List.all_eq_true] at yes
    refine ⟨yes.1.1,yes.1.2,fun r hit x mem => ?_⟩
    exact supports_iff.mp (by simpa [hit] using yes.2 (r,x) mem)

#print axioms supports_iff
#print axioms check_sound
end Optimizer.Sir.Execution.OutcomePhi.Plan

namespace Optimizer.Sir.Execution.OutcomePhi.Examples
open SSA Typed

private def widths (r : Nat) := if r < 7 || (r ≥ 12 && r % 2 == 1) then 1 else 2

/-- Three Boolean columns, four edges. Both branches have the same
    target on both ports. Replacing eight incoming operands costs six
    reconstruction instructions. -/
private def src : Source where
  width := widths
  sign := fun _ => false
  bit := fun _ => true
  entry := 0
  keys := [0,1,2,3]
  nodes := fun i => match i with
    | 0 => some ⟨[0,1],[.expr 2 (.imm 0 0) trivial, .expr 3 (.imm 1 0) trivial],
      .branch 0 ⟨1,[]⟩ ⟨2,[]⟩⟩
    | 1 => some ⟨[],[],.branch 1 ⟨3,[3,2,3]⟩ ⟨3,[2,3,3]⟩⟩
    | 2 => some ⟨[],[],.branch 1 ⟨3,[2,2,2]⟩ ⟨3,[2,2,3]⟩⟩
    | 3 => some ⟨[4,5,6],[.other (.runtimeEvent 0 [4,5,6])],.ret⟩
    | _ => none
  complete := by intro i b h; split at h <;> simp_all
  cfg := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps k h e m
    simp only [layout] at h
    split at h <;> simp at h
    all_goals rcases h with ⟨rfl,rfl⟩
    all_goals simp [Node.block,successors] at m
    all_goals rcases m with rfl|rfl <;> exact ⟨_,_,rfl,rfl⟩

private def table (r j : Nat) := if r = 6 then j != 2 else j == r-4

private abbrev Col := Column widths (fun _ => false) 7 4 table

private def columns : List Col :=
  [⟨4,[12,13],pair _ 7 12 13 true 0,13,⟨0,by decide,by decide⟩,rfl,rfl,rfl⟩,
   ⟨5,[14,15],pair _ 7 14 15 true 1,15,⟨1,by decide,by decide⟩,rfl,rfl,rfl⟩,
   ⟨6,[16,17],pair _ 7 16 17 false 2,17,⟨0,by decide,by decide⟩,rfl,rfl,rfl⟩]

private def plan : Plan widths (fun _ => false) where
  merge := 3
  selector := 7
  n := 4
  size := rfl
  keep := fun x => x < 4
  privateSel := by decide
  dropped := [4,5,6]
  hidden := by simp
  unobserved := by simp
  truth := table
  zone := fun i => i == 3
  columns := fun i => if i == 3 then columns else []
  stamps := fun i => if i == 1 then [(8,0),(9,1)] else if i == 2 then [(10,2),(11,3)] else []
  index := fun i q =>
    let tag := (if i == 1 then 0 else 2) + (if q == some true then 0 else 1)
    (8 + tag,tag)

private def masks (four : Bool) := Plane.infer (Plane.encoding (src.unit four) four)

set_option maxRecDepth 9000
set_option maxHeartbeats 1200000

theorem accepted (four : Bool) :
    plan.check (src.indexed four) (masks four) := by
  cases four <;> decide +kernel

theorem all_values (four : Bool) :
    let unit := src.unit four
    let out := (Plan.check_sound (accepted four)).unit
    Valid out ∧ signature unit.code = signature out.code ∧
      Related (lower four unit.code) (lower four out.code) := by
  apply (Plan.check_sound (accepted four)).correct
  unfold Plan.Allocated
  cases four <;> decide +kernel

theorem uses_ports :
    let code := (Plan.transform (src.unit true) plan).blocks
    (code 1).map Block.params = some [] ∧
    (code 3).map Block.params = some [7] ∧
    ((code 1).map fun b => (successors b.term).map Edge.args) = some [[8],[9]] ∧
    ((code 2).map fun b => (successors b.term).map Edge.args) = some [[10],[11]] := by
  decide +kernel

/-- An aliased tag on two different ports must fail the edge test. -/
theorem aliased (four : Bool) :
    let wrong := {plan with index := fun i _ => plan.index i (some true)}
    wrong.check (src.indexed four) (masks four) = false := by
  cases four <;> decide +kernel

/-- At a caller-provided predicate, the branch justifies a payload fact
    but does not justify clearing its mask, even in two-state mode. -/
theorem caller (four : Bool) :
    Plan.supports (src.indexed four) (masks four) 1
      (.branch 1 ⟨3,[3,2,3]⟩ ⟨3,[2,3,3]⟩) (some true) 1 true false = false := by
  cases four <;> decide +kernel

theorem raw_control (four : Bool) :
    Plan.supports (src.indexed four) (masks four) 1
      (.branch 1 ⟨3,[3,2,3]⟩ ⟨3,[2,3,3]⟩) (some true) 1 true true = true := by
  cases four <;> decide +kernel

theorem event_reads_mask (four : Bool) :
    let wrong := {plan with raw := [4], unobserved := by simp [plan]}
    wrong.check (src.indexed four) (masks four) = false := by
  cases four <;> decide +kernel

#print axioms raw_control
#print axioms event_reads_mask
#print axioms aliased
#print axioms caller
#print axioms accepted
#print axioms all_values
#print axioms uses_ports
end Optimizer.Sir.Execution.OutcomePhi.Examples
