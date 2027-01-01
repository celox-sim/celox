import SirAllocation
import SirBranchFacts
import SirDiamond
import SirPackExecute
import SirPackScan
import SirPasses

namespace Optimizer.Sir.Execution.Unused
open SSA Dce
variable {u : FiniteUnit} {i : Nat} {b : Block u.code.width} {s t : Frame u.code.width}

/-- One simultaneous sweep of unused definitions. Preserve parameters
    and operands of other dead instructions until a later round. -/
def marked (u : FiniteUnit) : Live := fun r =>
  (instructions u).any (fun i => (info i).readsAll) ||
  ((instructions u).flatMap fun i => (info i).uses).contains r ||
  (u.rows fun _ b => termUses b.term).contains r ||
  (u.rows fun _ b => b.params).contains r

theorem coverage (hb : u.code.blocks i = some b) (j : Instruction u.code.width)
    (m : j ∈ b.instructions) : Covered (marked u) (info j) := by
  have mem : j ∈ instructions u := FiniteUnit.rows_subset hb (fun _ t => t.instructions) m
  constructor
  · intro _ r hr
    have seen : r ∈ (instructions u).flatMap fun t => (info t).uses :=
      List.mem_flatMap.mpr ⟨j,mem,hr⟩
    simp [marked,seen]
  · intro all r
    have any : (instructions u).any fun t => (info t).readsAll :=
      List.any_eq_true.mpr ⟨j,mem,all⟩
    simp [marked,any]

theorem arguments (hb : u.code.blocks i = some b) (r : Nat) (m : r ∈ termUses b.term) :
    marked u r := by
  have seen := FiniteUnit.rows_subset hb (fun _ t => termUses t.term) m
  simp [marked,seen]

def block (u : FiniteUnit) (b : Block u.code.width) :=
  { b with instructions := sweep (marked u) b.instructions }

def unit (u : FiniteUnit) : ExecutionUnit :=
  { u.code with blocks := fun i => (u.code.blocks i).map (block u) }

def optimize (u : FiniteUnit) : FiniteUnit where
  code := unit u
  keys := u.keys
  covers := by
    intro i _ hb
    obtain ⟨b,h,_⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers i b h
  valid := by
    have eq : layout (unit u) = layout u.code := by
      funext i; simp only [layout,unit,Option.map_map]; rfl
    unfold validCFG
    rw [eq]; exact u.valid

theorem preserves (h : Valid u) : Valid (optimize u) := by
  apply Changes.preserves (track := marked u) _ h
  refine ⟨rfl,rfl,?_,?_⟩
  · intro i b hb
    refine ⟨block u b,by simp [optimize,unit,hb],?_,sweep_edits _ (coverage hb),
      fun r m => ⟨m,arguments hb r m⟩,rfl⟩
    change b.params = _
    symm
    apply List.filter_eq_self.mpr
    intro r m
    have seen := FiniteUnit.rows_subset hb (fun _ t => t.params) m
    simp [marked,seen]
  · intro i miss; simp [optimize,unit,miss]

#print axioms coverage
#print axioms arguments
#print axioms preserves
end Optimizer.Sir.Execution.Unused

namespace Optimizer.Sir.Execution.Unused
open SSA Dce
variable {u : FiniteUnit} {i : Nat} {b : Block u.code.width} {s t : Frame u.code.width}

def rel (u : FiniteUnit) (pc : Nat) (s : Frame u.code.width) (pc' : Nat)
    (t : Frame u.code.width) := pc = pc' ∧ Agree (marked u) s t

theorem finish_ok (hb : u.code.blocks i = some b) (h : Agree (marked u) s t) :
    ControlRel (rel u) (finish u.code b.term s) (finish (unit u) b.term t) := by
  have link : FrameLink (fun r => marked u r) s t := ⟨h.world,h.regs⟩
  simp only [finish,unit,link.chosen (arguments hb)]
  cases pick : choose b.term s with
  | inr => exact .exit _ h.world
  | inl e =>
    have edge := choose_mem pick
    obtain ⟨dst,ht,_⟩ := FiniteUnit.target_block hb edge
    have args := fun r m => arguments hb r
      (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,edge,m⟩))
    have both := link.edge_ok (ps := dst.params) args link
    simp only [ht,Option.bind_some,Option.map_some,block]
    generalize transfer s dst.params e.args s = left, transfer t dst.params e.args t = right at both ⊢
    cases both with
    | none => exact .exit _ h.world
    | some h => exact .go ⟨rfl,h.world,h.regs⟩

theorem sound (u : FiniteUnit) (four : Bool) :
    Related (lower four u.code) (lower four (optimize u).code) := by
  refine ⟨rel u, by simp [lower, signature, optimize, unit, block, Option.map_map, Function.comp_def],by rintro _ _ rfl _; exact ⟨rfl,rfl,fun _ _ => rfl⟩,?_⟩
  rintro i s _ t ⟨rfl,h⟩
  simp only [lower,optimize,unit]
  cases hb : u.code.blocks i with
  | none => exact ⟨rfl,.exit _ h.world⟩
  | some b =>
    obtain ⟨events,post,stop⟩ := body_sound four u.code.signed b.instructions h (coverage hb)
    refine ⟨events,?_⟩
    simp only [Option.map_some,block,stop]
    cases (body four u.code.signed (sweep (marked u) b.instructions) t).2.2 with
    | none => exact finish_ok hb post
    | some => exact .exit _ post.world

#print axioms finish_ok
#print axioms sound
end Optimizer.Sir.Execution.Unused

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected

abbrev Input := Diamond.Source

structure Pick (s : Input) (four : Bool) (pc idx : Nat) where
  layout : Layout s.unit four
  atSite : InPlace s.unit
  block : atSite.pc = pc
  pos : atSite.pre.length = idx
  task : Job layout atSite

abbrev Policy (four : Bool) := (s : Input) → (pc idx : Nat) → Option (Pick s four pc idx)

variable {four : Bool} (policy : Policy four)

def advance (s : Input) (pc idx : Nat) : Input :=
  match policy s pc idx with
  | none => s
  | some q =>
    let t := q.atSite.edit q.task.output
    ⟨t.unit,InPlace.preserves (q.task.fits s.valid) s.valid s.keys,s.keys⟩

def positions (u : FiniteUnit) :=
  u.rows fun pc b => (List.range b.instructions.length).reverse.map fun i => (pc,i)

/-- Visit original instruction indices backwards so earlier indices stay
    valid even when an insertion grows the block. -/
def visit (s : Input) (todo : List (Nat × Nat)) :=
  todo.foldl (fun s item => advance policy s item.1 item.2) s

def optimize (s : Input) : FiniteUnit :=
  if (instructions s.unit).any (fun i => (info i).readsAll) then s.unit
  else Unused.optimize (visit policy s (positions s.unit)).unit

/-- All helpers are explicit. Thus expending a fresh name inside a
    rewrite cannot expose it to a later whole-frame observation. -/
theorem explicit {s : Input} (read : Copies.Explicit s.unit) (pc idx : Nat) :
    Copies.Explicit (advance policy s pc idx).unit := by
  unfold advance
  split
  · exact read
  · rename_i q _
    intro i hi
    change Instruction s.unit.code.width at i
    obtain ⟨j,_,mem⟩ := List.mem_flatMap.mp hi
    simp only [Point.unit,Point.change,Option.map_map,Function.comp_def] at mem
    cases hb : s.unit.code.blocks j with
    | none => simp [hb] at mem; contradiction
    | some b =>
      simp only [hb,Option.map_some,Option.getD_some] at mem
      by_cases eq : j = q.atSite.pc
      · subst j
        rw [q.atSite.found] at hb
        cases hb
        simp only [Point.block,InPlace.edit,↓reduceIte] at mem
        change i ∈ q.atSite.pre ++ q.task.output ++ q.atSite.rest at mem
        rw [List.mem_append,List.mem_append] at mem
        rcases mem with (pre | out) | tail
        · exact read _ (q.atSite.subset pre)
        · have gen := q.task.generated
          rw [Job.output,join] at out
          rcases List.mem_append.mp out with m | last
          · exact clear gen _ m
          · cases List.mem_singleton.mp last; rfl
        · apply read
          apply FiniteUnit.rows_subset q.atSite.found (fun _ b => b.instructions)
          rw [q.atSite.split]
          exact List.mem_append_right _ tail
      · simp only [Point.block,InPlace.edit,eq,↓reduceIte] at mem
        exact read i (FiniteUnit.rows_subset hb (fun _ b => b.instructions) mem)
where
  clear {w : Nat → Nat} {used gs ds code args} (plan : Emitted w used gs ds code args) :
      ∀ i ∈ code, (info i).readsAll = false := by
    induction plan with
    | nil => exact fun _ m => by contradiction
    | one _ _ _ ih => exact ih
    | merged seg _ _ _ ih =>
      intro i m
      rcases List.mem_cons.mp m with rfl | rest
      · unfold helper; cases seg.src <;> rfl
      · exact ih _ rest

#print axioms explicit
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected

variable {four : Bool} (policy : Policy four)

theorem visit_sound (todo : List (Nat × Nat)) (s : Input) (read : Copies.Explicit s.unit) :
    Packed (Execution.lower four s.unit.code)
      (Execution.lower four (visit policy s todo).unit.code) := by
  induction todo generalizing s with
  | nil => exact (Related.refl _).packed
  | cons pair tail ih =>
    have step : Packed (Execution.lower four s.unit.code)
        (Execution.lower four (advance policy s pair.1 pair.2).unit.code) := by
      unfold advance
      split
      · exact (Related.refl _).packed
      · rename_i q _; exact (q.task.sound s.valid s.keys read).2
    exact step.trans (ih _ (explicit policy read _ _))

theorem result_ok (s : Input) :
    Valid (optimize policy s) ∧
    Packed (Execution.lower four s.unit.code) (Execution.lower four (optimize policy s).code) := by
  unfold optimize
  split
  · exact ⟨s.valid,(Related.refl _).packed⟩
  · rename_i ok
    have read : Copies.Explicit s.unit := by simpa [Copies.Explicit] using ok
    exact ⟨Unused.preserves (Diamond.Source.valid _),
      (visit_sound policy _ _ read).trans (Unused.sound _ _).packed⟩

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → Input)
    (scan : α → Policy four) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).unit.code)
      (roots.map fun a => (optimize (scan a) (units a)).code) :=
  equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    fun a => (result_ok (scan a) (units a)).2.aligned

#print axioms visit_sound
#print axioms result_ok
#print axioms all_inputs
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}
open Fresh
variable {gs : List Group} {ds args : List Nat} {code : Code w} {used : SSA.Set}

variable {cfg : Limits} {get : Nat → Option Segment} {g j : Group} {seg : Segment}

def Eligible (cfg : Limits) (w : Nat → Nat) : Group → Prop
  | .one .. => True
  | .merged xs r =>
    let n := span w xs
    emitRun xs.length n cfg.width ∧ n < 2^64 ∧ elements cfg r n

theorem grows (ok : Eligible cfg w g) (step : add cfg four w g x (get x) = some j) :
    Eligible cfg w j := by
  have ne : 0 < g.fields.length := by
    cases g with
    | one => exact Nat.zero_lt_one
    | merged xs r =>
      have m : emitRun xs.length (span w xs) cfg.width := ok.1
      simp [emit_run] at m
      change 0 < xs.length
      omega
  unfold add at step
  split at step
  · split at step
    · rename_i test
      cases step
      simp only [canMerge,combined_width,beyond_width,Bool.and_eq_true,
        Bool.not_eq_true',decide_eq_false_iff_not,Nat.not_lt,decide_eq_true_eq] at test
      rw [Eligible,span_cons,Nat.add_comm,List.length_cons]
      simp only [emit_run,Bool.and_eq_true,decide_eq_true_eq]
      exact ⟨⟨by omega,test.1.1.2⟩,test.1.1.1.2,test.2⟩
    · contradiction
  · contradiction

theorem push_ok (all : ∀ i ∈ gs, Eligible cfg w i) :
    ∀ i ∈ push cfg four w get x gs, Eligible cfg w i := by
  cases gs with
  | nil => exact fun _ m => List.mem_singleton.mp m ▸ (show Eligible cfg w (.one x (get x)) from trivial)
  | cons g gs =>
    simp only [push]
    split
    · rename_i hit
      intro i m
      rcases List.mem_cons.mp m with rfl | old
      · exact grows (all g List.mem_cons_self) hit
      · exact all _ (List.mem_cons_of_mem _ old)
    · intro i m
      rcases List.mem_cons.mp m with rfl | old
      · trivial
      · exact all _ old

theorem eligibility (hit : g ∈ scan cfg four w get xs) : Eligible cfg w g := by
  unfold scan at hit
  split at hit
  · obtain ⟨_,_,rfl⟩ := List.mem_map.mp hit; trivial
  · rename_i large; clear large
    induction xs generalizing g with
    | nil => contradiction
    | cons x xs ih => exact push_ok (get := get) (four := four) (x := x) (fun _ m => ih m) g hit

theorem whole_elements {e addr : Nat}
    (hit : Group.merged xs ⟨.mem addr,k⟩ ∈ scan cfg four w get ys)
    (known : cfg.element addr = some e) (cross : usePacked k (span w xs) e) :
    e ≠ 0 ∧ k % e = 0 ∧ mergedWidth k (span w xs) % e = 0 := by
  have checked := (eligibility hit).2.2
  rw [use_packed] at cross
  simpa [merged_width,elements,known,splits_element,cross] using checked

#print axioms grows
#print axioms push_ok
#print axioms eligibility
#print axioms whole_elements
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

variable {cfg : Limits} {get : Nat → Option Segment} {g j : Group} {seg : Segment}

def Sized (w : Nat → Nat) (get : Nat → Option Segment) :=
  ∀ x r, get x = some r → r.off + w x < 2^64

theorem bounded (cfg : Limits) (n d : Nat) (pre : Code u.code.width)
    (small : ∀ x, u.code.width x < 2^64) :
    (resolve l cfg pre n d).off + u.code.width d < 2^64 := by
  induction n generalizing d with
  | zero => simpa [resolve] using small d
  | succ n ih =>
    rw [resolve]
    split
    · rename_i src off _
      split
      · rename_i fit
        specialize ih src
        simp only [Nat.add_assoc]
        omega
      · exact Nat.zero_add _ ▸ small d
    · unfold direct
      split
      · split
        · rename_i lim
          exact of_decide_eq_true (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp lim).1).1
        · simp [small]
      · simp [small]

theorem table_size (cfg : Limits) (pre : Code u.code.width) (small : ∀ x, u.code.width x < 2^64) :
    Sized u.code.width (table l cfg pre) := by
  intro x r hit
  simp only [table] at hit
  split at hit
  · contradiction
  · cases hit; exact bounded _ _ _ _ small

def Ends (w : Nat → Nat) (g : Group) :=
  ∀ seg, g.base = some seg → seg.off + span w g.fields < 2^64

theorem grew (range : Sized w get) (hit : add cfg four w g x (get x) = some j) :
    Ends w j := by
  unfold add at hit
  split at hit
  · rename_i r d _ next
    split at hit
    · rename_i test
      cases hit
      intro seg val
      cases val
      have high := range _ _ next
      simp only [canMerge,adjacent_fields,Bool.and_eq_true,beq_iff_eq] at test
      rw [Group.fields,span_cons]; omega
    · contradiction
  · contradiction

theorem representable (range : Sized w get) (hit : g ∈ scan cfg four w get xs) :
    Ends w g := by
  have one (x : Nat) : Ends w (.one x (get x)) := by
    intro r m
    simpa [Group.fields,span] using range x r m
  unfold scan at hit
  split at hit
  · obtain ⟨_,_,rfl⟩ := List.mem_map.mp hit; apply one
  · rename_i large; clear large
    induction xs generalizing g with
    | nil => contradiction
    | cons x xs ih =>
      rw [List.foldr_cons,push.eq_def] at hit
      split at hit
      · cases List.mem_singleton.mp hit; exact one x
      · rename_i eq
        split at hit
        · rename_i found
          rcases List.mem_cons.mp hit with rfl | prev
          · exact grew range found
          · exact ih (by rw [eq]; exact List.mem_cons_of_mem _ prev)
        · rcases List.mem_cons.mp hit with rfl | prev
          · exact one x
          · exact ih (by rw [eq]; exact prev)

#print axioms bounded
#print axioms table_size
#print axioms grew
#print axioms representable
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected

namespace Examples

private def width : Nat → Nat
  | 3 => 96
  | 4 => 96
  | 5 => 64
  | _ => 32

private def cfg : Limits := ⟨128,fun _ => some 32⟩
private def fields : List Nat := [2,1,0]
private def prefixCode (store : Bool) : Code width :=
  [.load 0 4 0,.load 1 4 32] ++ (if store then [.store 4 0 32 1 (by decide)] else []) ++
    [.load 2 4 64]

private def input (store : Bool) : Typed.Source where
  width := width
  sign := fun _ => false
  bit := fun _ => true
  entry := 0
  keys := [0]
  nodes := fun i => if i = 0 then some ⟨[], (prefixCode store).map Line.other ++
    [.expr 3 (.concat fields) trivial,.other (.runtimeEvent 42 [3])], .ret⟩ else none
  complete := by intro i b h; split at h <;> simp_all
  cfg := by
    refine ⟨⟨_, _,rfl⟩,?_⟩
    intro i ps t hb e he
    simp only [layout] at hb
    split at hb <;> simp at hb
    obtain ⟨rfl,rfl⟩ := hb
    contradiction

theorem valid (store four : Bool) : Valid ((input store).unit four) := by
  apply check_iff.mp
  cases store <;> cases four <;> decide +kernel

private def run (store four : Bool) :=
  scan cfg four width (table ((input store).indexed four) cfg (prefixCode store)) fields

theorem merge : run false true = [.merged [2,1,0] ⟨.mem 4,0⟩] := by decide +kernel

theorem preserve_planes : run false false =
    [.one 2 (some ⟨.mem 4,64⟩),.merged [1,0] ⟨.mem 4,0⟩] := by decide +kernel

theorem barrier : run true true =
    [.one 2 (some ⟨.mem 4,64⟩),.one 1 none,.one 0 none] := by decide +kernel

private def point : InPlace ((input false).unit true) where
  pc := 0
  block := ⟨[],prefixCode false ++ [Coalesce.packReg 3 fields] ++ [.runtimeEvent 42 [3]],.ret⟩
  pre := prefixCode false
  source := [Coalesce.packReg 3 fields]
  rest := [.runtimeEvent 42 [3]]
  found := by simp [Typed.Source.unit,input,Node.block,Line.inst,Line.row,Expr.row,
    Sccp.concatOp,Sccp.Row.Pure.only,prefixCode]; rfl
  split := rfl

private def plan : Job ((input false).indexed true) point :=
  ⟨cfg,3,fields,rfl,[4],by
    change Fresh.Slots width _ (needed width (run false true).reverse) _
    rw [merge]
    exact .cons (by decide +kernel) rfl (.nil _)⟩

theorem emitted_register : written plan.output = [4,3] := by decide +kernel

theorem observes_same :
    Packed (Execution.lower true ((input false).unit true).code)
      (Execution.lower true (point.edit plan.output).unit.code) :=
  (plan.sound (valid false true) (by decide +kernel)
    (by unfold Copies.Explicit; decide +kernel)).2

end Examples

#print axioms Examples.valid
#print axioms Examples.merge
#print axioms Examples.preserve_planes
#print axioms Examples.barrier
#print axioms Examples.emitted_register
#print axioms Examples.observes_same
end Optimizer.Sir.Execution.Packing
