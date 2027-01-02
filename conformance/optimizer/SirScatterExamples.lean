import SirScatterDriver

namespace Optimizer.Sir.Execution.Scatter.Driver.Examples
open SSA Dce Typed Recognize ControlFlow Materialize Emit
open Projected.Scatter.Driver

/- Three independent inputs, two eight-bit lanes, and a single output.
   Out-of-range selectors must leave the original sixteen bits in place. -/
def width : Nat → Nat
  | 0 | 3 | 4 => 2
  | 1 | 11 | 19 => 16
  | 2 | 7 | 8 | 9 | 10 | 14 | 15 | 16 | 17 | 18 => 8
  | _ => 1

def rows : List (Line width) := [
  .other (.load 0 0 0),
  .other (.load 1 1 0),
  .other (.load 2 2 0),
  .expr 3 (.imm 0 0) trivial,
  .expr 4 (.imm 1 0) trivial,
  .expr 5 (.binary Match.equalityOp 0 3) trivial,
  .expr 6 (.binary Match.equalityOp 0 4) trivial,
  .expr 7 (.slice 1 0) trivial,
  .expr 8 (.slice 1 8) trivial,
  .expr 9 (.mux 5 2 7) ⟨rfl,rfl⟩,
  .expr 10 (.mux 6 2 8) ⟨rfl,rfl⟩,
  .expr 11 (.concat [10,9]) trivial,
  .other (.store 3 0 16 11 (by decide))]

def config (four : Bool) : Sccp.Mode := ⟨four,fun _ => false,fun _ => true,fun _ => false⟩

def original (body : List (Line width)) (four : Bool) : Block width :=
  ⟨[],body.map (Line.inst (config four)),.ret⟩

def build (body : List (Line width)) (four : Bool) : FiniteUnit where
  code := ⟨width,fun _ => false,0,fun pc => if pc = 0 then some (original body four) else none⟩
  keys := [0]
  covers := by
    intro pc b h
    simp at h
    exact List.mem_singleton.mpr h.1
  valid := by
    refine ⟨⟨[],.ret,rfl⟩,?_⟩
    intro pc ps term h
    simp [Execution.layout,original] at h
    obtain ⟨_,_,rfl⟩ := h
    simp [successors]

def typed (body : List (Line width)) (four : Bool) : Typed.Layout (build body four) four where
  bit := fun _ => true
  lines := fun _ => body
  source := by
    intro pc b hit
    change (if pc = 0 then some (original body four) else none) = some b at hit
    split at hit <;> try contradiction
    obtain rfl := Option.some.inj hit
    rfl

abbrev source := build rows
abbrev program := typed rows

def preferStore : Policy := ⟨fun _ => none, fun _ _ _ => some (24,12)⟩

theorem checked : SSA.check (source false) = true := by decide +kernel

theorem plan :
    (findBest preferStore (program false)).map locate = some (0,12) := by decide +kernel
#print axioms checked
#print axioms plan
end Optimizer.Sir.Execution.Scatter.Driver.Examples

namespace Optimizer.Sir.Execution.Scatter.Driver.Examples
open SSA Dce Typed Recognize ControlFlow Materialize Emit
open Projected.Scatter.Driver

def result := run preferStore false _ (program false)

theorem matched :
    (findBest preferStore (program false)).map (fun x =>
      let q := x.build.e.plan
      (q.ladder.first.test.selector,q.ladder.first.base,q.ladder.first.value,
       q.partition.upper,q.partition.peeled)) = some (0,(1,0),2,0,[1]) := by decide +kernel

theorem blocks : result.keys = [1,2,3,4,0] := by decide +kernel

def sitesAfter (u : FiniteUnit) := (instructions u).filterMap fun row => (info row).dst

theorem private_flags : sitesAfter result = [0,1,2,12,13] := by decide +kernel

theorem swept : Measure.counts result 11 = 0 := by decide +kernel

theorem tie_skips :
    run {preferStore with costs := fun _ _ _ => some (24,24)} false _ (program false) =
      source false := by
  let tied := {preferStore with costs := fun _ _ _ => some (24,24)}
  have h : (findBest tied (program false)).isNone = true := by decide +kernel
  have first : next tied (start (program false)) = none := by
    simp [next,start,Option.isNone_iff_eq_none.mp h,Projected.Scatter.Driver.initial,shouldSweep]
  change run tied false _ (program false) = _
  simp only [run,rejectMode,rejectUnit,checked,Bool.not_true,Bool.or_self,Bool.false_eq_true,↓reduceIte]
  have steps : bound (start (program false)) = 31 := by decide +kernel
  rw [finish,steps,rounds,first]
  rfl

theorem no_masks : run preferStore true _ (program true) = source true :=
  bypass _ _ _ (Or.inl rfl)

theorem trace (view : Memory → View) (roots : Roots Unit) :
    Equivalent false view (roots.map fun _ => (source false).code) (roots.map fun _ => result.code) := by
  have reads : Copies.Explicit (source false) := by
    have test : (instructions (source false)).all (fun i => !(info i).readsAll) := by decide +kernel
    simpa [List.all_eq_true,Copies.Explicit] using test
  exact Driver.all_inputs roots (fun _ => source false) (fun _ => preferStore)
    false (fun _ => program false) (fun _ => reads) (fun _ => by change [0].Nodup; decide) view
#print axioms matched
#print axioms blocks
#print axioms private_flags
#print axioms swept
#print axioms tie_skips
#print axioms no_masks
#print axioms trace
end Optimizer.Sir.Execution.Scatter.Driver.Examples

namespace Optimizer.Sir.Execution.Scatter.Driver.Examples
open SSA Dce Typed Recognize ControlFlow Materialize Emit
open Projected.Scatter.Driver

/- The outer update starts with the result of the inner one. A second
   selector match must use the new value (load 14). Removing the outer
   write alone leaves two slice uses of the inner vector until DCE. -/
def nested : List (Line width) := rows.dropLast ++ [
  .other (.load 14 4 0),
  .expr 15 (.slice 11 0) trivial,
  .expr 16 (.slice 11 8) trivial,
  .expr 17 (.mux 5 14 15) ⟨rfl,rfl⟩,
  .expr 18 (.mux 6 14 16) ⟨rfl,rfl⟩,
  .expr 19 (.concat [18,17]) trivial,
  .other (.store 3 0 16 19 (by decide))]

def before := start (typed nested false)

def pending := (next preferStore before).getD before

def again := (next preferStore pending).getD pending

theorem nested_valid : SSA.check before.unit = true := by decide +kernel

theorem outer_only :
    (offers preferStore before.layout).map locate = [(0,18)] := by decide +kernel

theorem waiting :
    (pending.dirty, Measure.counts pending.unit 11,
      (findBest preferStore pending.layout).isNone) = (true,3,true) := by decide +kernel

theorem exposed :
    (again.dirty, Measure.counts again.unit 11,
      (findBest preferStore again.layout).map locate) = (false,1,some (0,15)) := by decide +kernel

def finalUnit := run preferStore false before.unit before.layout

theorem second_rewrite : finalUnit.keys = [5,6,7,8,1,2,3,4,0] := by decide +kernel

theorem live : sitesAfter finalUnit = [0,1,2,14,20,21,22,23] := by decide +kernel

theorem exits : (rounds preferStore 4 before).isNone ∧
    (rounds preferStore 5 before).isSome := by decide +kernel
#print axioms nested_valid
#print axioms outer_only
#print axioms waiting
#print axioms exposed
#print axioms second_rewrite
#print axioms live
#print axioms exits
end Optimizer.Sir.Execution.Scatter.Driver.Examples
