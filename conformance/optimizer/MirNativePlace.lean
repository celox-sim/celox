import MirComponent
import MirNativePass

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Algebra
open Arithmetic.Algebra

def act (p : Typed.Input E) (u : Table) : Inst E → Table × Inst E
  | .scalar (.calc d e) =>
    let z := simplify (Typed.lower p) u e
    (learn u d z,.scalar (.calc d z))
  | .mem i a => (u,.mem (Bypass.bypass p a i) a)
  | i => (u,i)

def run (xs : Input E) := Scan.run (act (lower xs)) (seeds xs) xs

variable {xs : Input E} {d : Reg} {e : Arithmetic.Expr} {ins : Flow.Scope}

theorem mem {b : Block E} (m : b ∈ xs) (loc : Inst.scalar (.calc d e) ∈ b.body) :
    Arithmetic.Inst.calc d e ∈ (Typed.lower (lower xs)).flatten := by
  refine List.mem_flatten.mpr ⟨Typed.code b.lower,
    List.mem_map.mpr ⟨b.lower,List.mem_map_of_mem m,rfl⟩,?_⟩
  exact List.mem_append_left _ (List.mem_append_right _
    (List.mem_map.mpr ⟨_,List.mem_map_of_mem loc,rfl⟩))

theorem scan (known : Known (Typed.lower (lower xs)) u) (i : Inst E)
    (h : ∃ b ∈ xs, i ∈ b.body) :
    Known (Typed.lower (lower xs)) (act (lower xs) u i).1 ∧
    Typed.Local (lower xs) (original (Typed.lower (lower xs))) i.lower
      (act (lower xs) u i).2.lower := by
  cases i with
  | mem op a => exact ⟨known, Bypass.memory ..⟩
  | extra => exact ⟨known,.refl ..⟩
  | scalar i =>
    cases i with
    | «calc» d e =>
      obtain ⟨b,hb,m⟩ := h
      refine ⟨learned known (mem hb m),?_, one known d e⟩
      intro _
      change Ordinary (Arithmetic.Inst.op (E := E) (.calc d (simplify _ _ e)))
      cases simplify (Typed.lower (lower xs)) u e <;> rfl
    | _ => exact ⟨known,.refl ..⟩

theorem all_inputs (ok : Valid xs ins) : Valid (run xs) ins ∧ Equivalent xs (run xs) := by
  have init : Known (Typed.lower (lower xs)) (seeds xs) := fun _ _ _ _ base => base
  have rewrite := Scan.rewrite (ys := xs) init
    (act := act (lower xs)) (t := original (Typed.lower (lower xs)))
    (fun _ i h mem => scan h i mem)
  exact rewrite.sound ok (Arithmetic.Constants.seed_facts .x86 (Typed.valid ok).ssa)

end Algebra

#print axioms Algebra.mem
#print axioms Algebra.scan
#print axioms Algebra.all_inputs
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

variable {xs : Input E}

def expand (g : Inst E → List (Inst E)) (xs : Input E) :=
  xs.map (fun b => {b with body := b.body.flatMap g})

theorem expanded (g : Inst E → List (Inst E))
    (ok : ∀ i, Ordinary i.lower.op → ∀ j ∈ g i, Ordinary j.lower.op)
    (xs : Input E) : Bodies (graph xs) (graph (expand g xs)) := by
  have names : labels (graph (expand g xs)) = labels (graph xs) := by
    simp [labels,graph,expand,Typed.graph,lower,Typed.erase,Block.lower,Function.comp_def]
  refine ⟨names,?_,?_⟩
  · intro i b hb
    rw [← slot,names] at hb
    simp only [graph,Typed.graph,lower,expand,List.getElem?_map,Option.map_eq_some_iff] at hb
    obtain ⟨_,⟨_,⟨a,ma,rfl⟩,rfl⟩,rfl⟩ := hb
    refine ⟨Typed.erase a.lower,?_,rfl,rfl⟩
    rw [← slot]
    simp only [graph,Typed.graph,lower,List.getElem?_map,ma,Option.map_some]
  · rw [graph,graph,Typed.ordinary_iff,Typed.ordinary_iff]
    intro pre b hb i mi
    obtain ⟨_,m,rfl⟩ := List.mem_map.mp hb
    obtain ⟨x,hx,rfl⟩ := List.mem_map.mp m
    obtain ⟨v,here,rfl⟩ := List.mem_map.mp mi
    obtain ⟨j,mj,mv⟩ := List.mem_flatMap.mp here
    exact ok j (pre x.lower (List.mem_map_of_mem hx) _ (List.mem_map_of_mem mj)) v mv

theorem bodies (g : Inst E → Inst E) (ok : ∀ i, Ordinary i.lower.op → Ordinary (g i).lower.op)
    (xs : Input E) : Bodies (graph xs) (graph (change xs g)) := by
  have body := expanded (fun i => [g i]) (by simpa using ok) xs
  have eq (l : List (Inst E)) : l.flatMap (fun i => [g i]) = l.map g := by
    induction l <;> simp_all only [List.flatMap_nil,List.map_nil,List.flatMap_cons,
      List.map_cons,List.singleton_append]
  simp only [expand,eq] at body
  exact body

abbrev code (xs : Input E) := Typed.lower (lower xs)

theorem lower_change (g : Inst E → Inst E)
    (f : Arithmetic.Inst (Frame E) → Arithmetic.Inst (Frame E))
    (same : ∀ i, Typed.raise (g i).lower = f (Typed.raise i.lower))
    (phi : ∀ a : Phi, f (.other (.other a.op)) = .other (.other a.op))
    (term : ∀ id (ex : Exit E), f (Typed.term id ex) = Typed.term id ex) (xs : Input E) :
    code (change xs g) = (code xs).map (List.map f) := by
  simp only [code,Typed.lower,lower,change,List.map_map,Function.comp_def,transform,
    Typed.code,Block.lower,List.map_append,List.map_singleton,same,phi,term]

theorem calc_valid (d : Reg) (e : Arithmetic.Expr) :
    Ordinary (Arithmetic.Inst.op (E := E) (.calc d e)) := by cases e <;> rfl

#print axioms expanded
#print axioms bodies
#print axioms lower_change
#print axioms calc_valid
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Place
open Arithmetic.Component (adjust)
variable {xs : Input E} {ins : Flow.Scope}

def act (xs : Input E) : Inst E → Inst E
  | .scalar (.calc d e) =>
    match Arithmetic.Component.decode e with
    | some n => .scalar (.calc d (Arithmetic.Component.edited (code xs) d n))
    | none => .scalar (.calc d e)
  | i => i

theorem raised (xs : Input E) (i : Inst E) :
    Typed.raise (act xs i).lower = adjust (code xs) (Typed.raise i.lower) := by
  cases i with
  | extra | mem => rfl
  | scalar i =>
    cases i with
    | «calc» d e =>
      rw [act,adjust]
      simp only [Inst.lower,Typed.raise,Arithmetic.Component.node]
      cases Arithmetic.Component.decode e <;> rfl
    | _ => rfl

theorem ordinary (xs : Input E) (i : Inst E) :
    Ordinary i.lower.op → Ordinary (act xs i).lower.op := by
  intro h
  cases i with
  | extra | mem => exact h
  | scalar i =>
    cases i with
    | «calc» =>
      rw [act]
      split
      · exact calc_valid ..
      · exact h
    | _ => exact h

def run (xs : Input E) := change xs (act xs)

theorem lowered (xs : Input E) : code (run xs) = Arithmetic.Component.run (code xs) := by
  refine lower_change (act xs) (adjust (code xs)) (raised xs) (fun _ => rfl) ?_ xs
  intro id ex
  cases ex with
  | branch c => cases c <;> rfl
  | _ => rfl

theorem all_inputs (ok : Valid xs ins) : Valid (run xs) ins ∧ Equivalent xs (run xs) := by
  have row : Bodies (graph xs) (graph (run xs)) := bodies _ (ordinary xs) _
  have eq : program (graph (run xs)) = Arithmetic.source (Arithmetic.Component.run (code xs)) := by
    rw [← lowered]; exact (Typed.lower_eq _).symm
  have pre := Typed.valid ok
  refine ⟨row.legal ok ?_ ?_, row.shape.all_inputs ?_⟩
  · rw [eq,← source_eq]; exact Arithmetic.Component.writes_eq _
  · rw [eq]; exact Arithmetic.Component.ssa pre.ssa
  · intro e r n
    rw [eq,← source_eq]
    exact Arithmetic.Component.all_inputs pre.ssa pre.ctrl.realizes (start_entry _ _ e r) r n

end Place

#print axioms Place.raised
#print axioms Place.ordinary
#print axioms Place.lowered
#print axioms Place.all_inputs
end Optimizer.Mir.Native
