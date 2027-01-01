import SirSSACheck
import SirSelection
import SirTypedPipeline

/- Region contraction may collapse a different number of blocks on every
   visit. Relating equal frames at the boundaries makes the edit independent
   of the surrounding graph, including loops and arbitrary callers. -/
namespace Optimizer.Sir.Execution.Point
variable {u : FiniteUnit} {four : Bool} (p : Point u)

def Collapses (four : Bool) : Prop :=
  ∀ s, RunBlocks (lower four u.code) p.pc s (eval u four p.code p.term s).1
    (eval u four p.code p.term s).2

theorem aligned (h : p.Collapses four) :
    Aligned Eq (lower four u.code) (lower four p.unit.code) := by
  refine ⟨fun i s j t => i = j ∧ s = t, ?_,?_,?_⟩
  · simp [lower,signature,unit,change,params_block,Option.map_map,Function.comp_def]
  · rintro _ _ rfl _; exact ⟨rfl,rfl⟩
  rintro i s _ _ ⟨rfl,rfl⟩
  have matched (c : Control u.code.width) :
      ControlLink Eq (fun i s j t => i = j ∧ s = t) c c := by
    cases c with
    | go => exact .go ⟨rfl,rfl⟩
    | exit => exact .exit _ rfl
  cases hb : u.code.blocks i with
  | none =>
    have absent : p.unit.code.blocks i = none := by simp [unit,change,hb]
    exact .now (by simp [lower,hb,absent]) (by
      simp only [lower,hb,absent]; exact .exit _ rfl)
  | some b =>
    by_cases hi : i = p.pc
    · subst i
      apply AlignBlocks.pack (c := (eval u four p.code p.term s).2)
      · rw [p.runs_change hb]
        simpa only [block,if_true] using h s
      · rw [p.runs_change hb]
        simp only [block,if_true]
        exact matched _
    · apply AlignBlocks.now <;> rw [runs hb,p.runs_change hb] <;> simp only [block,hi,if_false]
      exact matched _

/-- Check the residual graph structurally, then sweep dead definitions.
    Neither operation requires test stimuli or an execution bound. -/
def commit (legal : SSA.Valid u) (h : p.Collapses four) :
    Process.Edit four ⟨u,legal⟩ :=
  let v := Reachable.apply p.unit
  if ok : SSA.check v then
    let valid := SSA.check_iff.mp ok
    ⟨⟨Dce.apply v,SSA.dce valid⟩,
      ((p.aligned h).then_related (Reachable.unit_sound _ _)).then_related
        (Dce.unit_sound v four)⟩
  else Process.keep _

#print axioms aligned
#print axioms commit
end Optimizer.Sir.Execution.Point
