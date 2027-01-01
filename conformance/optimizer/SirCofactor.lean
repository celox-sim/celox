import SirGuardedTransfer
import SirLateSplit
import SirSubgraph

/- The replacement map is local to one arm. Original names are read on
   the left, their current images on the right. The table contains final
   images: resolving a second time could change a simultaneous transfer. -/
namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate

structure Context where
  live : Live
  outputs : List Nat
  clear : List Nat
  cond : Nat
  zero : Option Nat

abbrev Table := List (Nat × Nat)

def resolve (tab : Table) (r : Nat) :=
  ((tab.find? fun p => p.1 == r).map Prod.snd).getD r

variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag : Bool}

/-- A later Ident can observe signedness even when the bit widths match. -/
def Typed (w : Nat → Nat) (sg : Nat → Bool) (d r : Nat) :=
  w r = w d ∧ sg r = sg d

def Knows (c : Context) (tab : Table) (r : Nat) :=
  c.live r ∨ r ∈ tab.map Prod.fst

def Private (c : Context) (d : Nat) :=
  (c.live d → d ∈ c.outputs) ∧ d ≠ c.cond ∧ d ∉ c.clear

def Fresh (c : Context) (tab : Table) (a : Nat) :=
  c.live a = false ∧ c.zero ≠ some a ∧ a ∉ tab.map Prod.snd

def Blank (c : Context) (t : Frame w) :=
  ∀ z, c.zero = some z → t.regs z = ⟨0,0⟩

structure Link (sg : Nat → Bool) (c : Context) (flag : Bool)
    (tab : Table) (s t : Frame w) : Prop where
  world : s.world = t.world
  regs : ∀ r, Knows c tab r → val s r = val t (resolve tab r)
  signed : ∀ r, Knows c tab r → sg (resolve tab r) = sg r
  internal : ∀ r ∈ tab.map Prod.fst, Private c r
  test : Matches flag (s.regs c.cond)
  clear : ∀ r ∈ c.clear, Plane.Clear (s.regs r)
  zero : Blank c t

@[simp] theorem hit (tab : Table) (d a : Nat) : resolve ((d,a) :: tab) d = a := by
  simp [resolve]

theorem miss (a : Nat) (ne : d ≠ r) : resolve ((d,a) :: tab) r = resolve tab r := by
  simp [resolve,ne]

theorem stable (ready : Knows c tab r) (fresh : Fresh c tab a) : a ≠ resolve tab r := by
  unfold resolve
  cases h : tab.find? (fun p => p.1 == r) with
  | some p =>
    intro eq
    exact fresh.2.2 (eq.symm ▸ List.mem_map_of_mem (List.mem_of_find?_eq_some h))
  | none =>
    change a ≠ r
    rintro rfl
    rcases ready with seen | bound
    · simp [fresh.1] at seen
    obtain ⟨p,m,rfl⟩ := List.mem_map.mp bound
    have no := List.find?_eq_none.mp h p m
    simp at no

theorem original (notLocal : r ∉ tab.map Prod.fst) : resolve tab r = r := by
  have absent : tab.find? (fun p => p.1 == r) = none := by
    apply List.find?_eq_none.mpr
    intro p m e
    exact notLocal (List.mem_map.mpr ⟨p,m,beq_iff_eq.mp e⟩)
  simp [resolve,absent]

theorem Link.inputs (h : Link sg c flag tab s t) {xs : List Nat}
    (ok : ∀ x ∈ xs, Knows c tab x) :
    operands s xs = operands t (xs.map (resolve tab)) := by
  simp only [operands,List.map_map]
  exact List.map_congr_left fun x m => h.regs x (ok _ m)

theorem Link.fixed (h : Link sg c flag tab s t) (known : c.live r) (outside : r ∉ c.outputs) :
    s.regs r = t.regs r := by
  have stayed := h.regs r (.inl known)
  rw [original (fun m => outside ((h.internal r m).1 known))] at stayed
  exact eq_of_heq (Value.mk.inj stayed).2

#print axioms hit
#print axioms miss
#print axioms stable
#print axioms original
#print axioms Link.inputs
#print axioms Link.fixed
end Optimizer.Sir.Execution.Cofactor

namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate
variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag four : Bool}

theorem Link.skip (h : Link sg c flag tab s t) (hidden : Private c d)
    (unused : ¬ Knows c tab d) (v : Word (w d)) :
    Link sg c flag tab (write id s d v) t where
  world := h.world
  regs := by
    intro x m
    have ne : d ≠ x := by rintro rfl; contradiction
    simpa [write,val,ne] using h.regs x m
  signed := h.signed
  internal := h.internal
  test := by simpa [write,hidden.2.1] using h.test
  clear := by
    intro r hr
    have ne : d ≠ r := by rintro rfl; exact hidden.2.2 hr
    simpa [write,ne] using h.clear r hr
  zero := h.zero

theorem Link.emit (h : Link sg c flag tab s t) (fresh : Fresh c tab a)
    (v : Word (w a)) : Link sg c flag tab s (write id t a v) where
  world := h.world
  regs := by
    intro x m
    simpa [val,write,stable m fresh] using h.regs x m
  signed := h.signed
  internal := h.internal
  test := h.test
  clear := h.clear
  zero := by
    intro z hz
    have ne : a ≠ z := by rintro rfl; exact fresh.2.1 hz
    simpa [write,ne] using h.zero z hz

theorem Link.bind (h : Link sg c flag tab s t) (hidden : Private c d)
    (v : Word (w d)) (eq : Value.mk (w d) v = val t a) (sign : sg a = sg d) :
    Link sg c flag ((d,a) :: tab) (write id s d v) t := by
  have prev : ∀ x, d ≠ x → Knows c ((d,a) :: tab) x → Knows c tab x := by
    intro x ne m
    simpa [Knows,Ne.symm ne] using m
  refine ⟨h.world,?_,?_,?_,?_,?_,h.zero⟩
  · intro x m
    by_cases ne : d = x
    · subst x; rw [hit]; simpa [val,write] using eq
    rw [miss a ne]
    simpa [val,write,ne] using h.regs x (prev x ne m)
  · intro x m
    by_cases ne : d = x
    · subst x; simpa using sign
    rw [miss a ne]
    exact h.signed x (prev x ne m)
  · intro x m
    rcases List.mem_cons.mp m with rfl | old
    · exact hidden
    · exact h.internal _ old
  · simpa [write,hidden.2.1] using h.test
  · intro r hr
    have ne : d ≠ r := by rintro rfl; exact hidden.2.2 hr
    simpa [write,ne] using h.clear r hr

theorem promote {n m : Nat} (v : Word n) (e : n = m) :
    Value.mk m (e ▸ v) = Value.mk n v := by cases e; rfl

theorem Link.use (h : Link sg c flag tab s t) (hidden : Private c d)
    (ty : Typed w sg d r) (available : Knows c tab r) :
    Link sg c flag ((d,resolve tab r) :: tab) (write id s d (ty.1 ▸ s.regs r)) t :=
  h.bind hidden _ ((promote _ ty.1).trans (h.regs r available))
    ((h.signed r available).trans ty.2)

#print axioms Link.skip
#print axioms Link.emit
#print axioms Link.bind
#print axioms promote
#print axioms Link.use
end Optimizer.Sir.Execution.Cofactor

namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate
variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag four : Bool}

/-- Producers can inspect memory and the declared operands. An opaque
    operation on the whole frame cannot be moved to one edge. -/
inductive Producer (n : Nat) where
  | load (addr offset : Nat)
  | imm (v : Word n)
  | op (args : List Nat) (f : Bool → Memory → List Value → Word n)
  | ident (src : Nat)

namespace Producer
variable {n : Nat} (p : Producer n)

def inputs : List Nat :=
  match p with
  | .op xs _ => xs
  | .ident x => [x]
  | _ => []

def inst (rename : Nat → Nat) (d : Nat) (fit : n = w d) : Instruction w :=
  match p with
  | .load a k => .load d a k
  | .imm v => .imm d (fit ▸ v)
  | .op xs f => .pureOp d (xs.map rename) (fun b m args => fit ▸ f b m args)
  | .ident x => .localOp (.ident d (rename x))

def value (four : Bool) (sg : Nat → Bool) (rename : Nat → Nat) (s : Frame w) : Word n :=
  match p with
  | .load a k =>
    let v := Execution.load s.world a k n
    if four then v else if n ≤ 64 then ⟨v.payload,0⟩ else v
  | .imm v => if four then v else ⟨v.payload,0⟩
  | .op xs f => f four s.world (operands s (xs.map rename))
  | .ident x => castWord n (sg (rename x)) (val s (rename x)).word

theorem run (rename : Nat → Nat) (fit : n = w d) :
    execute four sg (p.inst rename d fit) s =
      ([],write id s d (fit ▸ p.value four sg rename s),none) := by
  subst n
  cases p <;> rfl

theorem same (h : Link sg c flag tab s t)
    (ready : ∀ x ∈ p.inputs, Knows c tab x) :
    p.value four sg id s = p.value four sg (resolve tab) t := by
  cases p with
  | load => simp only [value,h.world]
  | imm => rfl
  | op xs => simp only [value,List.map_id,h.world,h.inputs (xs := xs) ready]
  | ident x =>
    have m := ready x List.mem_cons_self
    simp only [value,id,h.signed x m]
    exact congrArg (fun v : Value => castWord n (sg x) v.word) (h.regs x m)

theorem clone (p : Producer (w d)) (h : Link sg c flag tab s t)
    (hidden : Private c d) (fresh : Fresh c tab a) (ty : Typed w sg d a)
    (ready : ∀ x ∈ p.inputs, Knows c tab x) :
    ∃ l r, execute four sg (p.inst id d rfl) s = ([],l,none) ∧
      execute four sg (p.inst (resolve tab) a ty.1.symm) t = ([],r,none) ∧
      Link sg c flag ((d,a) :: tab) l r := by
  rw [run,run,p.same h ready]
  refine ⟨_,_,rfl,rfl,(h.emit fresh _).bind hidden _ ?_ ty.2⟩
  simp only [val,write,↓reduceDIte]
  exact (promote _ ty.1.symm).symm

#print axioms run
#print axioms same
#print axioms clone
end Producer
end Optimizer.Sir.Execution.Cofactor

namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate
variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag four : Bool}

/-- One-bit && and & are Mux(c,payload,0) only under the mask and
    type guards used by conditional_source_conditions. -/
def gate {m n : Nat} (logic signed : Bool) (k : Nat) (x : Word m) (y : Word n) : Word k :=
  if logic then Alu.trim k (Logic.eval false x y)
  else Alu.eval .band signed k x y

def product {m n : Nat} (logic swap signed : Bool) (k : Nat) (x : Word m) (y : Word n) :=
  if swap then gate logic signed k y x else gate logic signed k x y

theorem gate_clear {m n k : Nat} {x : Word m} {y : Word n} (logic swap signed : Bool)
    (one : m = 1) (fit : n = k) (narrow : k = 1) (known : Matches flag x) (clear : Plane.Clear y) :
    product logic swap signed k x y = if flag then (fit ▸ y) else ⟨0,0⟩ := by
  subst m n k
  obtain ⟨a,m⟩ := x
  obtain ⟨b,n⟩ := y
  obtain ⟨hm,rfl⟩ := known
  change m = 0 at hm
  change n = 0 at clear
  subst m n
  have bit (v : BitVec 1) : v = 0 ∨ v = 1 := by
    have size : v.toNat < 2 := v.isLt
    by_cases h : v.toNat = 0
    · exact .inl (BitVec.eq_of_toNat_eq h)
    · exact .inr (BitVec.eq_of_toNat_eq (show v.toNat = 1 by omega))
  rcases bit a with rfl | rfl <;> rcases bit b with rfl | rfl <;>
    cases swap <;> cases logic <;> cases signed <;> rfl

structure Gate (w : Nat → Nat) (sg : Nat → Bool) (c : Context) (d : Nat) where
  logic : Bool
  swap : Bool
  payload : Nat
  control : Typed w sg d c.cond
  data : Typed w sg d payload
  one : w d = 1
  known : payload ∈ c.clear

namespace Gate
variable (g : Gate w sg c d)

def inst : Instruction w :=
  if g.swap then Alu.binary w d g.payload c.cond (gate g.logic (sg g.payload) (w d))
  else Alu.binary w d c.cond g.payload (gate g.logic (sg c.cond) (w d))

theorem eval (h : Link sg c flag tab s t) :
    execute four sg g.inst s =
      ([],write id s d (if flag then (g.data.1 ▸ s.regs g.payload) else ⟨0,0⟩),none) := by
  have eq := gate_clear g.logic g.swap (sg d) (g.control.1.trans g.one)
    g.data.1 g.one h.test (h.clear _ g.known)
  cases swap : g.swap <;> simp only [inst,swap,Alu.binary_value,g.control.2,g.data.2,
    product,Bool.false_eq_true,↓reduceIte] at eq ⊢ <;> rw [eq]

end Gate

theorem Link.zero_use (h : Link sg c flag tab s t) (hidden : Private c d)
    (z : c.zero = some r) (ty : Typed w sg d r) :
    Link sg c flag ((d,r) :: tab) (write id s d ⟨0,0⟩) t := by
  apply h.bind hidden _ _ ty.2
  have zero (m n : Nat) (e : n = m) :
      Value.mk m ⟨0,0⟩ = Value.mk n ⟨0,0⟩ := by subst n; rfl
  unfold val
  rw [h.zero r z]
  exact zero _ _ ty.1

#print axioms gate_clear
#print axioms Gate.eval
#print axioms Link.zero_use
end Optimizer.Sir.Execution.Cofactor
