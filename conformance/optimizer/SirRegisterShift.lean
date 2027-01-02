import SirWorkingTargets

namespace Optimizer.Sir.Execution.Parallel.Relocation
open Projected.RegisterShift Targets
variable {w : Nat → Nat} {r b : Nat}

def reg (ro bo x : Nat) := advance x (base ro bo)

theorem adds (ro bo x : Nat) : reg ro bo x = x + ro := by
  rw [reg,relocate_base,relocate_op]

/-- The logical constant is not the array stride. The optional
    in-element bit offset is a second register, independent of the index. -/
inductive Address where
  | fixed (bit : Nat)
  | runtime (index : Nat)
  | element (index stride bit : Nat) (extra : Option Nat)
  | packed (bit stride : Nat)
  | run (index stride : Nat)

namespace Address

def tag : Address → Nat
  | .fixed .. => 0
  | .runtime .. => 1
  | .element .. => 2
  | .packed .. => 3
  | .run .. => 4

def args : Address → List Nat
  | .fixed .. | .packed .. => []
  | .runtime i | .run i _ => [i]
  | .element i _ _ inner => i :: inner.toList

def map (f : Nat → Nat) : Address → Address
  | .fixed k => .fixed k
  | .runtime i => .runtime (f i)
  | .element i size k inner => .element (f i) size k (inner.map f)
  | .packed k size => .packed k size
  | .run i size => .run (f i) size

def logical : Address → Offset
  | .fixed k => .exact k
  | .packed k size => .packed (Projected.RegisterShift.packed k size)
  | _ => .indexed

theorem uses (k : Address) (f : Nat → Nat) :
    (k.map f).args = k.args.map f := by
  cases k <;> simp [map,args]
  case element inner => cases inner <;> rfl

theorem classify (k : Address) :
    dynamic k.tag = k.logical.constant.isNone := by
  rw [relocate_dynamic]
  cases k <;> rfl

theorem preserve (k : Address) (f : Nat → Nat) :
    (k.map f).logical = k.logical ∧ (k.map f).tag = k.tag := by
  cases k <;> exact ⟨rfl,rfl⟩

theorem packed_bits (k size : Nat) :
    (Address.packed k size).logical.constant = some k := by
  rw [logical,relocate_packed]; rfl

/-- A register renaming preserves the logical bit position for every
    evaluation of index and intra-element registers. -/
def position (read : Nat → Nat) : Address → Nat
  | .fixed k | .packed k _ => k
  | .runtime i => read i
  | .element i size k inner => read i * size + k + (inner.map read).getD 0
  | .run i size => read i * size

theorem evaluate (k : Address) (f read read' : Nat → Nat)
    (same : ∀ i ∈ k.args, read' (f i) = read i) :
    position read' (k.map f) = position read k := by
  cases k with
  | element i size start inner =>
    cases inner <;> simp [map,position,same i (by simp [args])]
    exact same _ (by simp [args])
  | runtime i | run i _ => simp [map,position,same i (by simp [args])]
  | _ => rfl

end Address
open Address

#print axioms adds
#print axioms uses
#print axioms classify
#print axioms preserve
#print axioms packed_bits
#print axioms evaluate
end Optimizer.Sir.Execution.Parallel.Relocation

namespace Optimizer.Sir.Execution.Parallel.Relocation
open Projected.RegisterShift Targets
variable {w : Nat → Nat} {r b : Nat}

/-- The register visitor's input. Payload covers fields outside its
    domain, e.g. operation codes, literal values and runtime event ids.
    A summary represents an abstract instruction of the execution model. -/
inductive Form where
  | imm (d : Nat)
  | binary (d x y : Nat)
  | unary (d x : Nat)
  | load (d a : Nat) (off : Address) (n : Nat)
  | store (a : Nat) (off : Address) (n x : Nat) (tr : List Trigger) (sites : List Nat)
  | commit (a b : Nat) (off : Address) (n : Nat) (tr : List Trigger)
  | concat (d : Nat) (args : List Nat)
  | slice (d x k n : Nat)
  | mux (d c x y : Nat)
  | runtime (args : List Nat)
  | capture (args : List Nat)
  | enable (old new : Nat) (sites : List Nat)
  | external (d : Option Nat) (args : List Nat) (unknown : Bool)
  | call (frame : Nat) (args : List (Nat × Nat)) (outputs : List Nat) (d : Option Nat) (info : Option Call)
  | summary (d : Option Nat) (args : List Nat) (site : Site)

structure Row (Payload : Type) where
  form : Form
  data : Payload

def inputs : Form → List Nat
  | .imm .. => []
  | .binary _ x y | .enable x y _ => [x,y]
  | .unary _ x | .slice _ x .. => [x]
  | .load _ _ k _ | .commit _ _ k .. => k.args
  | .store _ k _ x .. => k.args ++ [x]
  | .mux _ c x y => [c,x,y]
  | .concat _ args | .runtime args | .capture args | .external _ args _ | .summary _ args _ => args
  | .call frame args .. => frame :: args.map Prod.snd

def output : Form → Option Nat
  | .imm d | .binary d .. | .unary d _ | .load d .. | .concat d _ | .slice d .. | .mux d .. => some d
  | .external d .. | .call _ _ _ d _ | .summary d .. => d
  | _ => none

def site : Form → Site
  | .load _ a k n => .load a k.logical n
  | .store a k n _ tr sites => .store a k.logical n (!tr.isEmpty) (!sites.isEmpty)
  | .commit a b k n tr => .commit a b k.logical n (!tr.isEmpty)
  | .call _ _ _ _ info => .effect info
  | .external _ _ unknown => if unknown then .effect none else .other
  | .summary _ _ view => view
  | _ => .other

def attachments : Form → List Trigger × List Nat
  | .store _ _ _ _ tr sites => (tr,sites)
  | .commit _ _ _ _ tr => (tr,[])
  | .enable _ _ sites => ([],sites)
  | _ => ([],[])

end Optimizer.Sir.Execution.Parallel.Relocation

namespace Optimizer.Sir.Execution.Parallel.Relocation
open Projected.RegisterShift Targets
variable {w : Nat → Nat} {r b : Nat}

/-- The visitor operates on a clone. Its destination is disjoint
    from every argument slot, even when two slots hold equal ids. -/
def visit (f : Nat → Nat) : Form → Form
  | .imm d => .imm (f d)
  | .binary d x y =>
    let xs := binary d x y
    .binary (f (binaryDst d x y)) (f (xs[0]?.getD x)) (f (xs[1]?.getD y))
  | .unary d x => .unary (f (unaryDst d x)) (f (unary d x))
  | .load d a off n => .load (f d) a (off.map f) n
  | .store a off n x tr sites => .store a (off.map f) n (f x) tr sites
  | .commit a b off n tr => .commit a b (off.map f) n tr
  | .concat d args => .concat (f d) (args.map f)
  | .slice d x k n => .slice (f (sliceDst d x)) (f (cut d x)) k n
  | .mux d c x y =>
    let xs := Projected.RegisterShift.mux d c x y
    .mux (f (muxDst d c x y)) (f (xs[0]?.getD c)) (f (xs[1]?.getD x)) (f (xs[2]?.getD y))
  | .runtime args => .runtime (args.map f)
  | .capture args => .capture (args.map f)
  | .enable x y sites =>
    let xs := capture x y
    .enable (f (xs[0]?.getD x)) (f (xs[1]?.getD y)) sites
  | .external d args unknown => .external (d.map f) (args.map f) unknown
  | .call frame args outputs d info =>
    .call (f frame) (args.map fun p => (p.1,f p.2)) outputs (d.map f) info
  | .summary d args s => .summary (d.map f) (args.map f) s

variable (f : Nat → Nat) (i : Form)

theorem map_inputs : inputs (visit f i) = (inputs i).map f := by
  cases i <;> simp [inputs,visit,Address.uses,List.map_map,Function.comp_def,
    relocate_binary,relocate_unary,relocate_slice,relocate_mux,relocate_capture]

theorem map_output : output (visit f i) = (output i).map f := by
  cases i <;> rfl

theorem preserve_site : site (visit f i) = site i := by
  cases i <;> simp [site,visit,(Address.preserve _ _).1]

theorem preserve_notifications : attachments (visit f i) = attachments i := by
  cases i <;> rfl

theorem preserve_slots (frame : Nat) (args : List (Nat × Nat)) (outs : List Nat)
    (dst : Option Nat) (info : Option Call) :
    ∃ args', visit f (.call frame args outs dst info) =
        .call (f frame) args' outs (dst.map f) info ∧ args'.map Prod.fst = args.map Prod.fst :=
  ⟨args.map fun p => (p.1,f p.2),rfl,by simp [List.map_map,Function.comp_def]⟩

def shift {α : Type} (ro bo : Nat) (x : Row α) : Row α := { x with form := visit (reg ro bo) x.form }

theorem unchanged {α : Type} (x : Row α) :
    (shift r b x).data = x.data ∧ site (shift r b x).form = site x.form ∧
      attachments (shift r b x).form = attachments x.form :=
  ⟨rfl,preserve_site _ _,preserve_notifications _ _⟩

#print axioms map_inputs
#print axioms map_output
#print axioms preserve_site
#print axioms preserve_notifications
#print axioms preserve_slots
#print axioms unchanged
end Optimizer.Sir.Execution.Parallel.Relocation

namespace Optimizer.Sir.Execution.Parallel.Relocation
open Projected.RegisterShift Targets
variable {w : Nat → Nat} {r b : Nat}

open Projected.Merge (bound)

def keys (i : Form) := inputs i ++ (output i).toList

theorem moved (i : Form) (f : Nat → Nat) :
    keys (visit f i) = (keys i).map f := by
  rw [keys,map_inputs,map_output,keys,List.map_append]
  cases output i <;> rfl

/-- A sparse register map, like the block map, reserves max + 1
    positions even if it is empty. The following unit starts there. -/
def joined {α : Type} (xs : List Nat) (left right : Nat → α) (i : Nat) :=
  if i < bound xs then left i else right (i - bound xs)

theorem disjoint (xs : List Nat) {i : Nat} (h : i ∈ xs) (j bo : Nat) :
    i < reg (bound xs) bo j := by
  rw [adds]
  exact Nat.lt_of_lt_of_le (EventGraph.below h) (Nat.le_add_left ..)

theorem first {α : Type} (xs : List Nat) (left right : Nat → α) {i : Nat}
    (h : i ∈ xs) (bo : Nat) : joined xs left right (reg 0 bo i) = left i := by
  simp [joined,adds,EventGraph.below h]

theorem second {α : Type} (xs : List Nat) (left right : Nat → α) (i bo : Nat) :
    joined xs left right (reg (bound xs) bo i) = right i := by
  rw [joined,adds,if_neg (by omega),Nat.add_sub_cancel]

theorem injective (ro bo x y : Nat) :
    reg ro bo x = reg ro bo y ↔ x = y := by simp [adds]

theorem within (xs ys : List Nat) {max : Nat} (room : bound xs + bound ys ≤ max)
    {i : Form} (valid : keys i ⊆ ys) {j : Nat}
    (use : j ∈ keys (visit (reg (bound xs) b) i)) : j < max := by
  rw [moved] at use
  obtain ⟨a,m,rfl⟩ := List.mem_map.mp use
  have := EventGraph.below (valid m)
  rw [adds]
  omega

/-- Include repeated uses, optional outputs and call arguments in
    register-map order. Instantiate metadata with widths, signs, values
    or their product. -/
theorem arguments {α : Type} (xs : List Nat) (left right : Nat → α) (bo : Nat)
    (i : Form) :
    (keys (visit (reg (bound xs) bo) i)).map (joined xs left right) =
      (keys i).map right := by
  simp [moved,List.map_map,Function.comp_def,second]

theorem earlier {α : Type} (xs : List Nat) (left right : Nat → α) (bo : Nat)
    (i : Form) (valid : keys i ⊆ xs) :
    (keys (visit (reg 0 bo) i)).map (joined xs left right) = (keys i).map left := by
  rw [moved,List.map_map]
  exact List.map_congr_left fun _ mem => first xs left right (valid mem) bo

#print axioms moved
#print axioms disjoint
#print axioms first
#print axioms second
#print axioms injective
#print axioms within
#print axioms arguments
#print axioms earlier
end Optimizer.Sir.Execution.Parallel.Relocation

namespace Optimizer.Sir.Execution.Parallel.Relocation
open Projected.RegisterShift Targets
variable {w : Nat → Nat} {r b : Nat}

/-- Recover the register and site views of the execution language.
    Opaque evaluators have no inspectable instruction body. Use their
    declared operands and call summary, preserving the reads-all flag
    separately on synthetic regions. -/
def form (info : Instruction w → Option Call) (i : Instruction w) : Form :=
  match i with
  | .imm d _ => .imm d
  | .load d a k => .load d a (.fixed k) (w d)
  | .store a k n x _ => .store a (.fixed k) n x [] []
  | .observedStore a k n x _ tr sites => .store a (.fixed k) n x tr sites
  | .commit a b k n tr => .commit a b (.fixed k) n tr
  | .runtimeEvent _ args => .runtime args
  | .localOp (.mux d c x y ..) => .mux d c x y
  | .localOp (.ident d x) => .unary d x
  | _ => .summary (Dce.info i).dst (Dce.info i).uses (project info i)

variable (info : Instruction w → Option Call) (i : Instruction w)

theorem representation :
    site (form info i) = project info i ∧ inputs (form info i) = (Dce.info i).uses ∧
      output (form info i) = (Dce.info i).dst := by
  cases i <;> try exact ⟨rfl,rfl,rfl⟩
  case localOp op => cases op <;> exact ⟨rfl,rfl,rfl⟩

theorem instruction (f : Nat → Nat) :
    site (visit f (form info i)) = project info i ∧
    inputs (visit f (form info i)) = (Dce.info i).uses.map f ∧
    output (visit f (form info i)) = (Dce.info i).dst.map f := by
  obtain ⟨a,b,c⟩ := representation info i
  rw [preserve_site,map_inputs,map_output,a,b,c]
  exact ⟨rfl,rfl,rfl⟩

def rows (u : FiniteUnit) (info : Instruction u.code.width → Option Call) (ro bo : Nat) :=
  (Access.code u).map fun inst => visit (reg ro bo) (form info inst)

theorem recovered (u : FiniteUnit) (info : Instruction u.code.width → Option Call) (ro bo : Nat) :
    (rows u info ro bo).map site = code u info := by
  rw [rows,List.map_map]
  exact List.map_congr_left fun _ _ => (instruction _ _ _).1

#print axioms representation
#print axioms instruction
#print axioms recovered
end Optimizer.Sir.Execution.Parallel.Relocation

namespace Optimizer.Sir.Execution.Parallel.Relocation
open Projected.RegisterShift Targets
variable {w : Nat → Nat} {r b : Nat}

open Hazards

variable (l : Rewrite.Layout)

def reports (i : Instruction w) :=
  (EventGraph.events l.toGraph i, Undefined.Sites.events l i)

/-- Read both event streams directly from the publication view.
    A variable offset has no static range, so it gets no certificate
    here. For captures these analyses inspect only list emptiness. -/
def staticReports : Site → Option (List Endpoints.Event × List Undefined.Event)
  | .load a off n => off.constant.map fun k =>
    reports (w := fun _ => n) l (.load 0 a k)
  | .store a off n tr sites => off.constant.map fun k =>
    reports (w := fun _ => n) l (.observedStore a k n 0 (Nat.le_refl n)
      (if tr then [(0,0)] else []) (if sites then [0] else []))
  | .commit a b off n _ => off.constant.map fun k =>
    reports (w := fun _ => n) l (.commit a b k n [])
  | .effect _ => some ([.opaqueAccess],[.observe none])
  | .other => some ([],[])

theorem precise (info : Instruction w → Option Call) (i : Instruction w) :
    staticReports l (project info i) = some (reports l i) := by
  cases i <;> try rfl
  case localOp op =>
    cases op <;> try rfl
    case other value => cases value <;> rfl
  case store a k n x fit =>
    cases n <;> simp [staticReports,project,Offset.constant,reports,EventGraph.events,
      Undefined.Sites.events,Undefined.Sites.reserve,Undefined.Sites.define,Visibility.reads,
      Projected.storeReads]
  case observedStore a k n x fit tr sites =>
    cases tr <;> cases sites <;> rfl

theorem after_shift (info : Instruction w → Option Call) (i : Instruction w) (f : Nat → Nat) :
    staticReports l (site (visit f (form info i))) = some (reports l i) := by
  rw [(instruction info i f).1,precise]

theorem block (info : Instruction w → Option Call) (xs : List (Instruction w)) (f : Nat → Nat) :
    ((xs.map fun i => visit f (form info i)).map site).mapM (staticReports l) =
      some (xs.map (reports l)) := by
  induction xs with
  | nil => rfl
  | cons i is ih =>
    simp only [List.map_cons,List.mapM_cons,after_shift,ih]
    rfl

#print axioms precise
#print axioms after_shift
#print axioms block
end Optimizer.Sir.Execution.Parallel.Relocation
