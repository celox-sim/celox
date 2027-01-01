import MirAlgebra
import MirAugment
import MirComponent
import MirNativeAddress
import MirNativePlace
import MirShiftExchange

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Expansion
open Flow.Augment (Supply Segment Changes)
variable {xs : Input E} {ins : Flow.Scope} {a : Supply} {first : Nat}
  {step : Inst E → List (Inst E)}

abbrev source (xs : Input E) := program (graph xs)

def extent (rs : List Reg) : Nat :=
  rs.foldr (fun d n => max (d.toNat+1) n) 0

def supply (xs : Input E) (first : Nat) (requested : List Reg) : Supply :=
  ⟨max first (extent (definitions (source xs) ++ used (source xs))),requested⟩

def Room (ins : Flow.Scope) (n : Nat) := ∀ x, ins x → x.toNat < n

structure Bounds (xs : Input E) (a : Supply) (ins : Flow.Scope) : Prop where
  write : ∀ d ∈ definitions (source xs), a.old d
  read : ∀ x ∈ used (source xs), a.old x
  input : ∀ x, ins x → a.old x

theorem extent_lt {rs : List Reg} (h : x ∈ rs) : x.toNat < extent rs := by
  induction rs with
  | nil => contradiction
  | cons d ds ih =>
    change x.toNat < max (d.toNat+1) (extent ds)
    rcases List.mem_cons.mp h with rfl | m
    · omega
    · exact Nat.lt_of_lt_of_le (ih m) (Nat.le_max_right ..)

theorem bounds (xs : Input E) (names : List Reg) (ok : Room ins first) :
    Bounds xs (supply xs first names) ins :=
  ⟨fun _ m => Nat.lt_of_lt_of_le (extent_lt (List.mem_append_left _ m)) (Nat.le_max_right ..),
   fun _ m => Nat.lt_of_lt_of_le (extent_lt (List.mem_append_right _ m)) (Nat.le_max_right ..),
   fun _ m => Nat.lt_of_lt_of_le (ok _ m) (Nat.le_max_left ..)⟩

theorem read (lo : Bounds xs a ins) {row : List (Op (Frame E))}
    (mem : row ∈ source xs) {i : Op (Frame E)} (hi : i ∈ row) : ∀ d ∈ reads i, a.old d :=
  fun _ hd => lo.read _ (List.mem_flatMap.mpr ⟨_,List.mem_flatten.mpr ⟨_,mem,hi⟩,hd⟩)

abbrev op (i : Inst E) := record i.lower.op

structure Rule (a : Supply) (step : Inst E → List (Inst E)) : Prop where
  ordinary : ∀ i, Ordinary i.lower.op → ∀ j ∈ step i, Ordinary j.lower.op
  one : ∀ i, (∀ x ∈ reads (op i), a.old x) → Segment a [op i] ((step i).map op)

end Expansion

#print axioms Expansion.extent_lt
#print axioms Expansion.bounds
#print axioms Expansion.read
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Expansion
open Flow.Augment (Supply Segment Changes)
variable {xs : Input E} {ins : Flow.Scope} {a : Supply} {first : Nat}
  {step : Inst E → List (Inst E)}

def before (b : Block E) :=
  b.phis.map Phi.op ++ b.body.map op ++ [transfer b.id b.exit]

def after (step : Inst E → List (Inst E)) (b : Block E) :=
  b.phis.map Phi.op ++ b.body.flatMap (fun i => (step i).map op) ++ [transfer b.id b.exit]

theorem source_eq (xs : Input E) : source xs = xs.map before := by
  simp [source,graph,program,Typed.graph,lower,Named.Block.code,Typed.erase,Block.lower,
    before,Function.comp_def]

theorem output_eq (xs : Input E) (step : Inst E → List (Inst E)) :
    source (expand step xs) = xs.map (after step) := by
  rw [source_eq,expand,List.map_map]
  simp [before,after,List.map_flatMap,Function.comp_def]

theorem row (lo : Bounds xs a ins) (good : Rule a step) {b : Block E} (m : b ∈ xs) :
    Segment a (before b) (after step b) := by
  have occurs : before b ∈ source xs := by rw [source_eq]; exact List.mem_map_of_mem m
  refine (Segment.append (Flow.Augment.rest ?_) (Flow.Augment.mapped b.body op
    (fun i => (step i).map op) ?_)).append (Flow.Augment.rest ?_)
  · intro i hi
    exact read lo occurs (List.mem_append_left _ (List.mem_append_left _ hi))
  · intro i hi
    exact good.one i (read lo occurs
      (List.mem_append_left _ (List.mem_append_right _ (List.mem_map_of_mem hi))))
  · intro i hi
    exact read lo occurs (List.mem_append_right _ hi)

theorem changes (lo : Bounds xs a ins) (good : Rule a step) :
    Changes a (source xs) (source (expand step xs)) := by
  rw [output_eq,source_eq]
  refine ⟨by simp,?_⟩
  intro i
  rw [Flow.block,Flow.block,List.getElem?_map,List.getElem?_map]
  cases h : xs[i]? with
  | none => exact .nil _
  | some b => exact row lo good (List.mem_of_getElem? h)

end Expansion

#print axioms Expansion.source_eq
#print axioms Expansion.output_eq
#print axioms Expansion.row
#print axioms Expansion.changes
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Expansion
open Flow.Augment (Supply Segment Changes)
variable {xs : Input E} {ins : Flow.Scope} {a : Supply} {first : Nat}
  {step : Inst E → List (Inst E)}

theorem between {ys : Input E} (ok : Valid xs ins) (lo : Bounds xs a ins)
    (h : Bodies (graph xs) (graph ys)) (diff : Changes a (source xs) (source ys)) :
    Valid ys ins ∧ Equivalent xs ys := by
  have eq := h.shape.cfg_eq ins
  refine ⟨⟨h.shape.valid ok.toValid, eq.symm ▸ diff.ssa ok.ssa lo.write lo.input,?_,
    h.ordinary ok.ordinary⟩,h.shape.all_inputs ?_⟩
  · intro d b hb phi m i r mem
    obtain ⟨v,hv,_,same⟩ := h.rows hb
    have old := ok.phi hv phi (same ▸ m) i r mem
    simp only [afterAt,eq,index,h.names]
    exact diff.after old
  · intro e r n
    exact diff.trace_eq _ _ _ (fun _ _ => rfl)

theorem all_inputs (ok : Valid xs ins) (lo : Bounds xs a ins) (good : Rule a step) :
    Valid (expand step xs) ins ∧ Equivalent xs (expand step xs) := by
  have h := expanded step good.ordinary xs
  have diff := changes lo good
  exact between ok lo h diff

theorem unchanged (i : Inst E) (read : ∀ d ∈ reads (op i), a.old d) :
    Segment a [op i] ([i].map op) := .unchanged read

theorem pure (d : Reg) (e : Arithmetic.Expr) :
    op (E := E) (.scalar (.calc d e)) = Arithmetic.code d e :=
  (Typed.raise_eq (.calc d e)).symm

end Expansion

#print axioms Expansion.between
#print axioms Expansion.all_inputs
#print axioms Expansion.unchanged
#print axioms Expansion.pure
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Filter
variable {xs : Input E} {ins : Flow.Scope}

/-- Selective sinking uses the branch-level alias analysis with its
    own iteration budget. The full copy pass uses the definition walk. -/
def aliases (xs : Input E) (n : Nat) :=
  Copies.table .x86 (Copies.analyze .x86 (project xs) n) (project xs)

def table (xs : Input E) (n : Nat) (use : Reg → Bool) : Aliases.Table :=
  fun d => if use d then aliases xs n d else none

def rep (xs : Input E) (n : Nat) (use : Reg → Bool) :=
  Aliases.resolve (table xs n use) (definitions (program (graph xs)))

def keep (xs : Input E) (n : Nat) (use : Reg → Bool) (d : Reg) :=
  (table xs n use d).isNone

def run (xs : Input E) (n : Nat) (use : Reg → Bool) :=
  prune (rep xs n use) (keep xs n use) xs

theorem proof (ok : Valid xs ins) (n : Nat) (use : Reg → Bool) :
    Flow.Proven (cfg (graph xs) ins) (program (graph xs))
      (Copies.fits .x86 (Copies.analyze .x86 (project xs) n)) (table xs n use) := by
  have h := (Typed.valid ok).ssa
  have orig := Copies.proven (p := project xs) h (Copies.inferred .x86 h n)
  rw [← source_eq]
  have selected (d x : Reg) (hit : table xs n use d = some x) :
      aliases xs n d = some x := (Option.ite_none_right_eq_some.mp hit).2
  refine ⟨⟨?_,?_⟩,orig.inputs,?_⟩
  · intro d ne
    obtain ⟨x,eq⟩ := Option.ne_none_iff_exists.mp ne
    exact orig.covered d (by rw [show Copies.table _ _ _ d = some x from selected d x eq.symm]; nofun)
  · intro i m d x dest edge
    exact orig.source i m d x dest (selected d x edge)
  · intro i m d dest e snap r valid
    have fact := orig.produces i m d dest e snap r valid
    exact ⟨fact.1,fun x edge => fact.2 x (selected d x edge)⟩

theorem lowered (xs : Input E) (n : Nat) (use : Reg → Bool) :
    program (Edit.graph (keep xs n use) (rep xs n use) (graph xs)) =
      Flow.propagate (table xs n use) (rep xs n use) (program (graph xs)) := by
  rw [Edit.program_eq]
  have eq : (Edit.keep (keep xs n use) : Op (Frame E) → _) =
      Flow.retain (table xs n use) := by funext i; cases i <;> rfl
  rw [Flow.propagate,Flow.sweep,Flow.renamed,List.map_map]
  unfold Edit.row
  rw [eq]; rfl

theorem all_inputs (ok : Valid xs ins) (n : Nat) (use : Reg → Bool) :
    Valid (run xs n use) ins ∧ Equivalent xs (run xs n use) := by
  have pro := proof ok n use
  have via := Aliases.resolve_ok pro.covered (pro.toTracks.forest ok.ssa)
  have shape := Edit.shape (keep xs n use) (rep xs n use) (graph xs)
  change Legal (graph (run xs n use)) ins ∧ ∀ e r,
    Sir.Trace.observe (Named.run (graph (run xs n use))) (start (graph (run xs n use)) e r) =
    Sir.Trace.observe (Named.run (graph xs)) (start (graph xs) e r)
  rw [run,graph_eq]
  refine ⟨Edit.legal _ _ ok ?_ ?_, shape.all_inputs ?_⟩
  · rw [lowered]; exact Flow.ssa ok.ssa pro.toTracks via
  · intro i _ _ _ r _ old
    rw [lowered]
    exact Flow.linked_outgoing ok.ssa pro.toTracks via i r old
  · intro e r m
    rw [lowered]
    exact Flow.sound ok.ssa (routes ok).realizes pro via (start_entry _ _ e r) r m

end Filter

#print axioms Filter.proof
#print axioms Filter.lowered
#print axioms Filter.all_inputs
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Expansion
open Flow.Augment (Supply Segment Changes)
variable {xs : Input E} {ins : Flow.Scope} {a : Supply} {first : Nat}
  {step : Inst E → List (Inst E)}

open Arithmetic (Expr evaluates)
open Uses
variable {d h : Reg} {e l k : Expr}

theorem pure_reads (d : Reg) (e : Expr) :
    reads (Arithmetic.code (E := E) d e) = e.inputs := by
  obtain ⟨f,h⟩ := Arithmetic.shape (E := E) d e
  rw [h]; rfl

theorem pair (hit : a.reserve d = some h) (old : ∀ x ∈ e.inputs, a.old x)
    (left : l.inputs ⊆ e.inputs) (right : k.inputs ⊆ h :: e.inputs)
    (eval : ∀ r, k.value (write r (some h) (l.value r)) = e.value r) :
    Segment (E := E) a [Arithmetic.code d e] [Arithmetic.code h l, Arithmetic.code d k] := by
  have dest (d : Reg) (e : Expr) : destination (Arithmetic.code (E := E) d e) = some d :=
    Arithmetic.calc_dst d e
  have args (d : Reg) (e : Expr) : ordinary (Arithmetic.code (E := E) d e) = e.inputs :=
    Arithmetic.calc_args d e
  refine ⟨?_,?_,?_,?_⟩
  · simp [writes,dest]
  · simpa [writes,dest] using Supply.pair_limit hit
  · intro s pre
    simp only [Flow.Defined,args,Flow.add,dest] at pre ⊢
    refine ⟨fun _ m => pre.1 _ (left m),fun x m => ?_,trivial⟩
    rcases List.mem_cons.mp (right m) with rfl | mem
    · exact .inr rfl
    · exact .inl (pre.1 _ mem)
  · intro b c _ env r z prev
    have eq : e.value r = e.value z := Expr.same fun _ m => prev _ (old _ m)
    simp only [exec_cons,evaluates,eval,eq]
    exact ⟨rfl,(prev.extra (Supply.fresh hit) _).update _ _⟩

end Expansion

#print axioms Expansion.pure_reads
#print axioms Expansion.pair
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Expansion
open Flow.Augment (Supply Segment Changes)
variable {xs : Input E} {ins : Flow.Scope} {a : Supply} {first : Nat}
  {step : Inst E → List (Inst E)}

open Arithmetic.Component (full)

def identityMask (h : Reg) : Arithmetic.Expr := .immediate .x86 h (.andImm full)

def splitRoot (a : Supply) : Inst E → List (Inst E)
  | .scalar (.calc d e) =>
    match a.reserve d with
    | some h => [.scalar (.calc h e), .scalar (.calc d (identityMask h))]
    | none => [.scalar (.calc d e)]
  | i => [i]

theorem split_ok (a : Supply) : Rule (E := E) a (splitRoot a) := by
  constructor
  · intro i pre j m
    cases i with
    | extra | mem => exact (List.mem_singleton.mp m).symm ▸ pre
    | scalar i =>
      cases i with
      | «calc» d e =>
        rw [splitRoot] at m
        split at m
        · simp only [List.mem_cons,List.not_mem_nil,or_false] at m
          rcases m with rfl | rfl <;> exact calc_valid ..
        · rw [List.mem_singleton.mp m]; exact pre
      | _ => rw [List.mem_singleton.mp m]; exact pre
  · intro i read
    cases i with
    | extra | mem => exact unchanged _ read
    | scalar i =>
      cases i with
      | «calc» d e =>
        rw [splitRoot]
        split
        next h hit =>
          rw [pure,pure_reads] at read
          simp only [List.map_cons,List.map_nil,pure]
          apply pair hit read (List.Subset.refl _)
          · change [h] ⊆ _
            simp
          · intro r
            change write r (some h) (e.value r) h &&& full = _
            rw [BitVec.and_allOnes]
            simp [write]
        next => exact unchanged _ read
      | _ => exact unchanged _ read

end Expansion

#print axioms Expansion.split_ok
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Masks
open Arithmetic.Component (parent maskRoot eligible members combine planned)
open Expansion (Room source supply splitRoot)
variable {xs : Input E} {ins : Flow.Scope} {first : Nat}

def needsTemp (xs : Input E) (d : Reg) :=
  let p := code xs
  (parent p d).isNone && eligible p d && componentAlloc (maskRoot p d) (combine (members p d))

def splitRoots (xs : Input E) (first : Nat) :=
  let names := (definitions (source xs)).filter (needsTemp xs)
  expand (splitRoot (supply xs first names)) xs

theorem split (ok : Valid xs ins) (room : Room ins first) :
    Valid (splitRoots xs first) ins ∧ Equivalent xs (splitRoots xs first) :=
  Expansion.all_inputs ok (Expansion.bounds xs _ room) (Expansion.split_ok _)

/-- Interior masks have become copies. Only these copies are removed.
    Phi and control operands participate in the original user count. -/
def interior (xs : Input E) (d : Reg) :=
  let p := code xs
  maskRoot p d && (parent p d).isSome && (planned p d).isSome

def relocate (xs : Input E) := Filter.run (Place.run xs) 0 (interior xs)
def sink (xs : Input E) (first : Nat) := relocate (splitRoots xs first)
def run (xs : Input E) (first : Nat) := Algebra.run (Shifts.run (sink xs first))

theorem relocation (ok : Valid xs ins) : Valid (relocate xs) ins ∧ Equivalent xs (relocate xs) := by
  obtain ⟨middle,one⟩ := Place.all_inputs ok
  obtain ⟨last,two⟩ := Filter.all_inputs middle 0 (interior xs)
  exact ⟨last,Typed.Equivalent.trans one two⟩

theorem sink_ok (ok : Valid xs ins) (room : Room ins first) :
    Valid (sink xs first) ins ∧ Equivalent xs (sink xs first) := by
  obtain ⟨middle,one⟩ := split ok room
  obtain ⟨last,two⟩ := relocation middle
  exact ⟨last,Typed.Equivalent.trans one two⟩

theorem all_inputs (ok : Valid xs ins) (room : Room ins first) :
    Valid (run xs first) ins ∧ Equivalent xs (run xs first) := by
  obtain ⟨middle,one⟩ := sink_ok ok room
  obtain ⟨shifted,two⟩ := Shifts.all_inputs middle
  obtain ⟨last,three⟩ := Algebra.all_inputs shifted
  exact ⟨last,Typed.Equivalent.trans (Typed.Equivalent.trans one two) three⟩

end Masks

#print axioms Masks.split
#print axioms Masks.relocation
#print axioms Masks.sink_ok
#print axioms Masks.all_inputs
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Masks.Examples
open Arithmetic (Expr)
open Arithmetic.Component (parent full low)
def input (k l : Word) (short : Bool) : Input Word :=
  [⟨0,[],[.scalar (.load 0 64 id),.scalar (.load 1 64 id),
     .scalar (.calc 2 (.immediate .x86 0 (.andImm k))),
     .scalar (.calc 3 (.immediate .x86 1 (.andImm l))),
     .scalar (.calc 4 (.binary (if short then .narrow .and else .wide .and) 2 3))],.ret 0⟩]

def expressions (xs : Input Word) :=
  (xs.flatMap Block.body).filterMap fun i => match i with
    | .scalar (.calc d e) => some (d,e)
    | _ => none

set_option maxRecDepth 8000
set_option maxHeartbeats 1500000

theorem low_result : expressions (sink (input 0xff 0x5a5a false) 5) =
    [(5,.binary (.narrow .and) 0 1),(4,.immediate .x86 5 (.andImm32 0x5a))] := by
  decide +kernel

theorem narrow : expressions (sink (input full full true) 5) =
    [(5,.binary (.narrow .and) 0 1),(4,.immediate .x86 5 (.andImm32 0xffffffff))] := by
  decide +kernel

theorem high_result : expressions (sink (input full 0x100000000 false) 100) =
    [(100,.binary (.wide .and) 0 1),(4,.immediate .x86 100 (.andImm 0x100000000))] := by
  decide +kernel

theorem exhausted : expressions (sink (input 4 6 false) 4294967295) =
    expressions (input 4 6 false) := by decide +kernel

def join : Input Word :=
  (input 0xff 0xff false).map (fun b => {b with exit := .jump 8}) ++
  [⟨8,[⟨5,[(0,2)]⟩],[],.ret 0⟩]

theorem shared : parent (code join) 2 = none ∧ expressions (sink join 6) = expressions join := by
  decide +kernel

/-- A masked shift followed by another right shift. Bypassing the first
    shift would read the overwritten AND register without its mask. -/
def pair (k : Word) (shared : Bool) : Input Word :=
  [⟨0,[],[.scalar (.load 0 64 id), .scalar (.calc 1 (.literal k)),
    .scalar (.calc 2 (.binary (.wide .and) 0 1)),
    .scalar (.calc 3 (.immediate .x86 2 (.shrImm 32))),
    .scalar (.calc 4 (.immediate .x86 3 (.shrImm 4)))],
    if shared then .jump 1 else .ret 0⟩] ++
  (if shared then [⟨1,[⟨5,[(0,2)]⟩],[],.ret 0⟩] else [])

theorem delayed_mask : expressions (Shifts.run (pair 0x55aa00000007 false)) =
    [(1,.literal 0x55aa00000007),
     (2,.immediate .x86 0 (.shrImm 32)),(3,.immediate .x86 2 (.andImm32 0x55aa)),
     (4,.immediate .x86 3 (.shrImm 4))] := by decide +kernel

theorem shared_phi : expressions (Shifts.run (pair 0x55aa00000007 true)) =
    expressions (pair 0x55aa00000007 true) := by decide +kernel

def consecutive (m n : BitVec 8) : Input Word :=
  [⟨0,[],[.scalar (.load 0 64 id),
    .scalar (.calc 1 (.immediate .x86 0 (.shlImm m))),
    .scalar (.calc 2 (.immediate .x86 1 (.shlImm n)))],.ret 0⟩]

theorem crosses_word :
    (expressions (Shifts.run (consecutive 33 31))).getLast? = some (2,.literal 0) ∧
    (expressions (Shifts.run (consecutive 32 31))).getLast? =
      some (2,.immediate .x86 0 (.shlImm 63)) := by decide +kernel

end Masks.Examples

#print axioms Masks.Examples.delayed_mask
#print axioms Masks.Examples.shared_phi
#print axioms Masks.Examples.crosses_word
#print axioms Masks.Examples.low_result
#print axioms Masks.Examples.narrow
#print axioms Masks.Examples.high_result
#print axioms Masks.Examples.exhausted
#print axioms Masks.Examples.shared
end Optimizer.Mir.Native
