import SirMotionBody

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

/-- Registers moved to the end of one predecessor can only use
    previously moved definitions or values public on that edge. -/
def slice (u : FiniteUnit) (o : Owner) (src dst : Nat) : Slice where
  take := fun r => o r == some src &&
    (u.code.blocks dst).any (fun b => (written b.instructions).contains r)
  input := fun r => publicReg o r ∧ r ∉ owned u dst ∧ available u src (owned u src) r

def Jumps (u : FiniteUnit) (src dst : Nat) :=
  ∃ b e, u.code.blocks src = some b ∧ b.term = .jump e ∧ e.target = dst

def blockCode (u : FiniteUnit) (j : Nat) :=
  ((u.code.blocks j).map Block.instructions).getD []

def prelude (u : FiniteUnit) (o : Owner) (i : Nat) : Code u.code.width :=
  match (u.code.blocks i).map Block.term with
  | some (.jump e) => (slice u o i e.target).code (blockCode u e.target)
  | _ => []

structure Source (g : Join.Scan u four) (o : Owner) (j : Nat) (b : Block u.code.width) : Prop where
  localOK : Local o (g.rows j)
  params : ∀ r ∈ b.params, publicReg o r
  results : ∀ r ∈ dsts (g.plans j), publicReg o r
  term : ∀ r ∈ termUses b.term, publicReg o r
  jump : ∀ r ∈ written b.instructions, ∀ i, o r = some i → Jumps u i j

structure Supply (g : Join.Scan u four) (o : Owner) (i j : Nat) (b : Block u.code.width) : Prop where
  ok : (slice u o i j).OK four u.code.signed false b.instructions
  covers : ∀ p ∈ g.plans j, (slice u o i j).relevant (p.value i)

structure Ready (g : Join.Scan u four) (o : Owner) : Prop where
  source : ∀ i b, u.code.blocks i = some b → Source g o i b
  edge : ∀ i b, u.code.blocks i = some b → ∀ e ∈ successors b.term,
    ∀ t, u.code.blocks e.target = some t → Supply g o i e.target t

theorem selected (hz : u.code.blocks dst = some z) :
    (slice u o src dst).take r ↔ o r = some src ∧ r ∈ written z.instructions := by
  simp [slice,hz]

theorem outside (h : Valid u) (hz : u.code.blocks dst = some z) (src : Nat)
    (m : available u dst z.params r) : ¬(slice u o src dst).take r :=
  fun bad => (h.scope hz).fresh _ ((selected hz).mp bad).2 m

theorem Ready.code (p : Ready g o) (hb : u.code.blocks src = some b)
    (he : edge ∈ successors b.term) (hz : u.code.blocks edge.target = some z) :
    prelude u o src = (slice u o src edge.target).code z.instructions := by
  by_cases jump : b.term = .jump edge
  · simp [prelude,hb,jump,blockCode,hz]
  have none (r : Nat) (mem : r ∈ written z.instructions) : o r ≠ some src := by
    intro eq
    obtain ⟨b',e,hb',term,_⟩ := (p.source _ _ hz).jump _ mem _ eq
    cases hb'.symm.trans hb
    rw [term,successors,List.mem_singleton] at he
    exact jump (he.symm ▸ term)
  have empty : (slice u o src edge.target).code z.instructions = [] := by
    apply List.filter_eq_nil_iff.mpr
    intro inst mem
    intro hit
    obtain ⟨r,defn,h⟩ := Slice.move_iff.mp hit
    exact none r (List.mem_filterMap.mpr ⟨_,mem,defn⟩) ((selected hz).mp h).1
  rw [empty,prelude,hb,Option.map_some]
  generalize b.term = k at jump he ⊢
  cases k <;> simp_all [successors]

theorem stop (hb : u.code.blocks src = some b) (none : successors b.term = []) :
    prelude u o src = [] := by
  rw [prelude,hb,Option.map_some]
  generalize b.term = k at none ⊢
  cases k <;> first | rfl | contradiction

#print axioms selected
#print axioms outside
#print axioms Ready.code
#print axioms stop
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

def block (g : Join.Scan u four) (o : Owner) (i : Nat) (b : Block u.code.width) :=
  { g.block i b with instructions := retain o (g.rows i) ++ prelude u o i }

def change (g : Join.Scan u four) (o : Owner) : ExecutionUnit :=
  { u.code with blocks := fun i => (u.code.blocks i).map (block g o i) }

def unit (g : Join.Scan u four) (o : Owner) : FiniteUnit where
  code := change g o
  keys := u.keys
  covers := by
    intro i b hb
    obtain ⟨_,h,_⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ h
  valid := by
    have eq : layout (change g o) = layout g.unit.code := by
      funext i
      simp only [layout,change,Join.Scan.unit,Join.Scan.change,Option.map_map]
      rfl
    unfold validCFG
    rw [eq]
    exact g.unit.valid

theorem cfg (g : Join.Scan u four) (o : Owner) : edges (unit g o) = edges u := by
  rw [← g.cfg]
  funext i
  simp only [edges,unit,change,Join.Scan.unit,Join.Scan.change,Option.map_map]
  rfl

theorem public_left (x : publicReg o r) (mem : r ∈ written (edited (g.rows src))) :
    r ∈ written (block g o src b).instructions := by
  simp only [block,written_append]
  exact List.mem_append_left _ ((left o _ r).mpr ⟨mem,x⟩)

theorem Ready.early (p : Ready g o) (hb : u.code.blocks src = some b) (s : Frame u.code.width) :
    ∃ t, body four u.code.signed (prelude u o src) s = ([],t,none) ∧ FrameLink (publicReg o) s t := by
  cases edges : successors b.term with
  | nil =>
    rw [stop hb edges]
    exact ⟨_,rfl,FrameLink.refl _ s⟩
  | cons e es =>
    have he : e ∈ successors b.term := by rw [edges]; exact List.mem_cons_self
    obtain ⟨z,hz,_⟩ := FiniteUnit.target_block hb he
    rw [p.code hb he hz]
    obtain ⟨t,run,world,unchanged⟩ := (p.edge _ _ hb _ he _ hz).ok.executes s
    refine ⟨t,run,⟨world.symm,fun r pub => (unchanged r ?_).symm⟩⟩
    intro mem
    have got := ((selected hz).mp (Slice.code_written.mp mem).2).1
    simp [publicReg,got] at pub

#print axioms cfg
#print axioms public_left
#print axioms Ready.early
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

theorem append {es : List (Join.Edit w)} {v : Frame w} {as bs : List Nat} {prev : Nat}
    (tr : transfer t as bs t = some v) (link : FrameLink (publicReg o) s v)
    (nd : (dsts (picks es)).Nodup) :
    ∃ out, transfer t (as ++ dsts (picks es)) (bs ++ args (picks es) prev) t = some out ∧
      FrameLink (current o es) s out ∧ ∀ q ∈ picks es, val out q.dst = val t (q.value prev) := by
  rw [transferred tr]
  obtain ⟨out,_,hit,_,_⟩ := FrameLink.transfer (s := t) (t := t) (ys := args (picks es) prev)
    (FrameLink.refl (fun _ => True) v) (widths _ prev) rfl
  refine ⟨_,hit,⟨link.world.trans (Bypass.Plan.transfer_world hit).symm,?_⟩,?_⟩
  · exact fun r m => (link.regs r m.1).trans (Layout.same_reg (Subst.transfer_keeps m.2 hit)).symm
  · intro q m
    rw [Bypass.actual hit (List.mem_map_of_mem m),zipped _ nd m]

theorem begin_edge {x y v : Frame u.code.width}
    (h : Valid u) (hz : u.code.blocks dst = some z)
    (tr : transfer x z.params edge.args x = some v) (link : FrameLink (publicReg o) x y) :
    (slice u o src dst).Same false (available u dst z.params) v y := by
  refine Slice.Same.start _ (fun _ m => outside h hz src m)
    ((Bypass.Plan.transfer_world tr).trans link.world) ?_
  rintro r ⟨pub,away,_⟩
  rw [at_block hz,decls,List.mem_append] at away
  exact (Layout.same_reg (Subst.transfer_keeps (not_or.mp away).1 tr)).trans (link.regs _ pub)

theorem Supply.predicted {y v x : Frame u.code.width} (sup : Supply g o src dst z)
    (h : Valid u) (hz : u.code.blocks dst = some z)
    (same : (slice u o src dst).Same false (available u dst z.params) v y)
    (run : body four u.code.signed ((slice u o src dst).code z.instructions) y = ([],x,none))
    {t : Frame u.code.width} (installed : ∀ q ∈ g.plans dst, val t q.dst = val x (q.value src)) :
    Forecast four u.code.signed src (g.rows dst) v t := by
  intro q mem pre post eq done
  rw [g.source hz] at eq
  have shape := h.scope hz
  have ok := sup.ok
  rw [eq] at shape ok run
  have need := sup.covers q mem
  have ready : after (available u dst z.params) pre (q.value src) := by
    apply shape.parts.2.uses.1
    simp only [Pick.value, Projected.path_arg, Pick.inst, required, info, pureDef]
    split <;> simp
  have result := same.final ok shape done ready need
  rw [run] at result
  exact (installed q mem).trans (congrArg (Value.mk _) result.symm)

#print axioms append
#print axioms begin_edge
#print axioms Supply.predicted
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

def rel (g : Join.Scan u four) (o : Owner) (i : Nat) (s : Frame u.code.width)
    (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ Entered u four i s ∧ ∃ prev, Ahead o four u.code.signed prev (g.rows i) s t

variable {v y x : Frame u.code.width}

theorem Ready.cross (p : Ready g o) (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four src v) (hb : u.code.blocks src = some b)
    (done : (body four u.code.signed b.instructions v).2.2 = none)
    (before : FrameLink (publicReg o) (body four u.code.signed b.instructions v).2.1 y)
    (pre : body four u.code.signed (prelude u o src) y = ([],x,none))
    (unchanged : FrameLink (publicReg o) y x)
    (picked : choose b.term (body four u.code.signed b.instructions v).2.1 = .inl edge) :
    let old := (body four u.code.signed b.instructions v).2.1
    ∃ z a out, u.code.blocks edge.target = some z ∧
      transfer old z.params edge.args old = some a ∧
      transfer x (g.block edge.target z).params (g.edge src edge).args x = some out ∧
      rel g o edge.target a edge.target out := by
  have he := choose_mem picked
  obtain ⟨z,hz,fit⟩ := FiniteUnit.target_block hb he
  let old := (body four u.code.signed b.instructions v).2.1
  have link : FrameLink (publicReg o) old x :=
    ⟨before.world.trans unchanged.world,fun r m => (before.regs _ m).trans (unchanged.regs _ m)⟩
  have eq : edge.args.map (val old) = edge.args.map (val x) :=
    List.map_congr_left fun r m => congrArg (Value.mk _) (link.regs _
      ((p.source _ _ hb).term r (List.mem_append_right _ (List.mem_flatMap.mpr ⟨_,he,m⟩))))
  obtain ⟨a,t,l,r,after⟩ := link.transfer fit eq
  let step : Took u four src v edge a := ⟨b,z,hb,hz,done,picked,l⟩
  have nd : (dsts (picks (g.rows edge.target))).Nodup := by
    apply names
    rw [g.source hz]
    exact (h.scope hz).unique
  obtain ⟨out,next,live,assigned⟩ := append (prev := src) r
    (after.sub (fun _ m => .inr m)) nd
  rw [p.code hb he hz] at pre
  have same := begin_edge (src := src) h hz (edge := edge) l before
  have forecast := (p.edge _ _ hb _ he _ hz).predicted h hz same pre assigned
  exact ⟨_,_,_,hz,l,next,rfl,.step visit step,src,live,g.votes h read visit step,forecast⟩

theorem Ready.terminal (p : Ready g o) (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four src v) (hb : u.code.blocks src = some b)
    (done : (body four u.code.signed b.instructions v).2.2 = none)
    (before : FrameLink (publicReg o) (body four u.code.signed b.instructions v).2.1 y)
    (pre : body four u.code.signed (prelude u o src) y = ([],x,none))
    (unchanged : FrameLink (publicReg o) y x) :
    ControlRel (rel g o) (finish u.code b.term (body four u.code.signed b.instructions v).2.1)
      (finish (change g o) (g.term src b.term) x) := by
  have use := (p.source _ _ hb).term
  simp only [finish,change,g.taken hb,unchanged.chosen use,before.chosen use]
  cases choice : choose b.term (body four u.code.signed b.instructions v).2.1 with
  | inr => exact .exit _ (before.world.trans unchanged.world)
  | inl e =>
    obtain ⟨z,a,out,hz,first,last,post⟩ := p.cross h read visit hb done before pre unchanged choice
    have dest : (g.edge src e).target = e.target := rfl
    simp only [Sum.map_inl,dest,hz,Option.map_some,Option.bind_some,first,block,last]
    exact .go post

#print axioms Ready.cross
#print axioms Ready.terminal
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

theorem start (g : Join.Scan u four) (o : Owner) (mem : Memory) (seed : Seed) :
    rel g o u.code.entry (preload u.code.width mem seed) u.code.entry (preload u.code.width mem seed) := by
  have empty : picks (g.rows u.code.entry) = [] := g.entry
  exact ⟨rfl,.start _ _,0,.refl ..,by simp [Votes,empty],by simp [Forecast,empty]⟩

theorem Ready.sound (p : Ready g o) (h : Valid u) (read : Copies.Explicit u) :
    Related (lower four u.code) (lower four (unit g o).code) := by
  refine ⟨rel g o, by simp [lower, signature, unit, change, block, Join.Scan.block, g.entry, dsts, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl seed
    exact start g o m seed
  rintro pc s _ t ⟨rfl,visit,prev,ahead⟩
  simp only [lower,unit,change]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl,.exit _ ahead.link.world⟩
  | some b =>
    have shape := h.scope hb
    rw [← g.source hb] at shape
    obtain ⟨events,err,world,post⟩ := parallel (p.source pc b hb).localOK shape ahead
    rw [g.source hb] at events err world post
    simp only [Option.map_some,block,Join.Scan.block,body_append]
    cases stop : (body four u.code.signed b.instructions s).2.2 with
    | some =>
      rw [← err,stop]
      exact ⟨events,.exit _ world⟩
    | none =>
      obtain ⟨x,pre,link⟩ := p.early hb (body four u.code.signed (retain o (g.rows pc)) t).2.1
      simp only [← err,stop,pre,List.append_nil]
      exact ⟨events,p.terminal h read visit hb stop (post stop) pre link⟩

#print axioms start
#print axioms Ready.sound
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

def base (g : Join.Scan u four) (o : Owner) (src : Nat) (b : Block u.code.width) :=
  (g.block src b).params ++ written (retain o (g.rows src))

theorem block_at (g : Join.Scan u four) (o : Owner) (hb : u.code.blocks src = some b) :
    (unit g o).code.blocks src = some (block g o src b) := by
  simp [unit,change,hb]

theorem at_motion (g : Join.Scan u four) (o : Owner) (hb : u.code.blocks src = some b) :
    owned (unit g o) src = base g o src b ++ written (prelude u o src) := by
  rw [at_block (block_at g o hb)]
  simp [decls,base,block,List.append_assoc]
  exact written_append _ _

theorem base_sub (g : Join.Scan u four) (o : Owner) (hb : u.code.blocks src = some b) :
    (base g o src b).Sublist (owned g.unit src) := by
  have atJ : g.unit.code.blocks src = some (g.block src b) := by
    simp [Join.Scan.unit,Join.Scan.change,hb]
  rw [at_block atJ]
  exact (List.filter_sublist.filterMap _).append_left _

theorem base_public (h : Source g o src b) (mem : r ∈ base g o src b) : publicReg o r := by
  rcases List.mem_append.mp mem with par | reg
  · exact (List.mem_append.mp par).elim (h.params r) (h.results r)
  · exact ((left _ _ _).mp reg).2

theorem origin (mem : r ∈ written (prelude u o src)) : o r = some src := by
  unfold prelude at mem
  split at mem
  · have h := (Slice.code_written.mp mem).2
    exact beq_iff_eq.mp (Bool.and_eq_true_iff.mp h).1
  · contradiction

theorem unique_prelude (h : Valid u) (o : Owner) (hb : u.code.blocks src = some b) :
    (written (prelude u o src)).Nodup := by
  simp only [prelude,hb,Option.map_some]
  split
  · rename_i e he
    have term : b.term = .jump e := Option.some.inj he
    obtain ⟨t,ht,_⟩ := FiniteUnit.target_block (e := e) hb (by rw [term]; exact List.mem_cons_self)
    rw [blockCode,ht]
    exact (h.scope ht).unique.sublist (List.filter_sublist.filterMap _)
  · exact .nil

theorem Ready.distinct (p : Ready g o) (h : Valid u) (i : Nat) : (owned (unit g o) i).Nodup := by
  cases hb : u.code.blocks i with
  | none => simp [owned,unit,change,hb]
  | some b =>
    rw [at_motion g o hb]
    refine List.nodup_append.mpr ⟨((g.perm i).nodup_iff.mp (h.owned i)).sublist
      (base_sub g o hb),unique_prelude h o hb,?_⟩
    rintro r mem _ moved rfl
    have different := base_public (p.source _ _ hb) mem
    simp [publicReg,origin moved] at different

theorem Ready.site (p : Ready g o) (mem : r ∈ owned (unit g o) src) :
    (publicReg o r ∧ r ∈ owned u src) ∨ o r = some src := by
  cases hb : u.code.blocks src with
  | none => simp [owned,unit,change,hb] at mem
  | some b =>
    rw [at_motion g o hb] at mem
    rcases List.mem_append.mp mem with localSite | moved
    · exact .inl ⟨base_public (p.source _ _ hb) localSite,
        (g.perm src).mem_iff.mpr ((base_sub g o hb).subset localSite)⟩
    · exact .inr (origin moved)

theorem Ready.unique (p : Ready g o) (h : Valid u) (keys : u.keys.Nodup) :
    (sites (unit g o)).Nodup := by
  refine distinct_sites keys (fun i _ => p.distinct h i) ?_
  intro i _ j _ r l k
  rcases p.site l with ⟨pub,mem⟩ | left <;> rcases p.site k with ⟨pub',mem'⟩ | right
  · exact h.owner mem mem'
  · simp [publicReg,right] at pub
  · simp [publicReg,left] at pub'
  · exact Option.some.inj (left.symm.trans right)

#print axioms block_at
#print axioms at_motion
#print axioms base_sub
#print axioms base_public
#print axioms origin
#print axioms unique_prelude
#print axioms Ready.distinct
#print axioms Ready.site
#print axioms Ready.unique
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

theorem filter_defined {a b : SSA.Set} (visible : SSA.Set) (select : Instruction w → Bool)
    (orig : defined k xs a) (inputs : ∀ r, a r → visible r → b r)
    (reads : ∀ inst ∈ xs.filter select, ∀ r ∈ required inst, visible r)
    (writes : ∀ inst ∈ xs, ∀ r, (info inst).dst = some r → visible r → select inst) :
    defined .ret (xs.filter select) b := by
  induction xs generalizing a b with
  | nil => intro r m; contradiction
  | cons inst xs ih =>
    have rest := fun j m => writes j (List.mem_cons_of_mem inst m)
    have tail (j) (m : j ∈ xs.filter select) := reads j
      (List.mem_filter.mpr ⟨List.mem_cons_of_mem inst (List.mem_filter.mp m).1,(List.mem_filter.mp m).2⟩)
    rw [List.filter_cons]
    split
    · rename_i take
      refine ⟨fun r m => inputs _ (orig.1 _ m)
        (reads _ (List.mem_filter.mpr ⟨List.mem_cons_self,take⟩) _ m),
        ih orig.2 ?_ tail rest⟩
      exact fun r avail used => avail.imp_left (fun was => inputs r was used)
    · rename_i skip
      apply ih orig.2 _ tail rest
      exact fun r avail used => inputs r
        (avail.resolve_right fun hit => skip (writes _ List.mem_cons_self _ hit used)) used

theorem same_owner (g : Join.Scan u four) (hb : u.code.blocks src = some b) (pub : publicReg o r) (m : r ∈ owned u src) :
    r ∈ base g o src b := by
  have tgt : g.unit.code.blocks src = some (g.block src b) := by simp [Join.Scan.unit,Join.Scan.change,hb]
  have mem := (g.perm src).mem_iff.mp m
  rw [at_block tgt] at mem
  rcases List.mem_append.mp mem with arg | instr
  · exact List.mem_append_left _ arg
  · exact List.mem_append_right _ ((left _ _ _).mpr ⟨instr,pub⟩)

theorem prior_after (g : Join.Scan u four) (pub : publicReg o r) (prev : prior u src r) :
    prior (unit g o) src r := by
  obtain ⟨i,ne,dom,m⟩ := prior_iff.mp prev
  refine prior_iff.mpr ⟨i,ne,?_,?_⟩
  · unfold dominates; rw [cfg]; exact dom
  · cases hb : u.code.blocks i with
    | none => simp [owned,hb] at m
    | some b =>
      rw [at_motion g o hb]
      exact List.mem_append_left _ (same_owner g hb pub m)

def startSet (g : Join.Scan u four) (o : Owner) (src : Nat) (b : Block u.code.width) :=
  available (unit g o) src (g.block src b).params

def middle (g : Join.Scan u four) (o : Owner) (src : Nat) (b : Block u.code.width) :=
  after (startSet g o src b) (retain o (g.rows src))

theorem available_mid (g : Join.Scan u four) (hb : u.code.blocks src = some b)
    (pub : publicReg o r) (ready : available u src (owned u src) r) :
    middle g o src b r := by
  rcases ready with localSite | prev
  · exact (List.mem_append.mp (same_owner g hb pub localSite)).imp_left Or.inl
  · exact .inl (.inr (prior_after g pub prev))

theorem Ready.defined_base (p : Ready g o) (h : Valid u) (hb : u.code.blocks src = some b) :
    defined .ret (retain o (g.rows src)) (startSet g o src b) := by
  have orig := h.uses _ _ hb
  rw [← g.source hb] at orig
  have all : defined b.term (edited (g.rows src)) (available u src (g.block src b).params) := by
    apply reduced orig
    rintro r ((par | prev) | new)
    · exact .inl (List.mem_append_left _ par)
    · exact .inr prev
    · exact .inl (List.mem_append_right _ new)
  apply filter_defined (publicReg o) (keep o) all _ (p.source _ _ hb).localOK.live
  · exact fun _ _ _ dst pub => (kept dst).mpr pub
  · rintro r (par | prev) pub
    · exact .inl par
    · exact .inr (prior_after g pub prev)

#print axioms filter_defined
#print axioms same_owner
#print axioms prior_after
#print axioms available_mid
#print axioms Ready.defined_base
end Optimizer.Sir.Execution.Motion
