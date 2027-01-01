import MirMemory

namespace Optimizer.Mir.X86
open MirDce Projected

/-- A state access may have a function window. The last word is the
    frame register relative to the state register. For other bases the
    placement is absent. No separation or alignment of registers is needed. -/
abbrev Placement := Option ((Int × Int) × Word)

namespace Placement

def window (p : Placement) : XWindow := p.map Prod.fst

def keep (p : Placement) (old new : Int) := xSameBase (window p) true old new

/-- Convert the complete wrapping address to the selected register.
    Only the original static displacement determines the register. -/
def resolve (p : Placement) (off : Int) (sum : Word) : Word :=
  match p with
  | none => sum
  | some ((base,size),reg) =>
    if (xFrameOperand (some (base,size)) true off).isSome
    then reg + (sum - BitVec.ofInt 64 base) else sum

theorem agrees (w : XWindow) (sim : Bool) (off : Int) :
    xUsesFrame w sim off = (xFrameOperand w sim off).isSome := by
  rw [frame_uses,frame_operand]
  cases sim <;> rfl

theorem selection (w : XWindow) (sim : Bool) (a b : Int) :
    xSameBase w sim a b = true ↔
      (xFrameOperand w sim a).isSome = (xFrameOperand w sim b).isSome := by
  rw [frame_base,agrees,agrees,beq_iff_eq]

theorem stable (p : Placement) (a b : Int) (ok : keep p a b) :
    resolve p b = resolve p a := by
  have eq := (selection (window p) true a b).mp ok
  rcases p with _|⟨⟨base,size⟩,reg⟩
  · rfl
  · change (xFrameOperand (some (base,size)) true a).isSome = _ at eq
    funext sum
    simp only [window,Option.map_some] at eq
    simp only [resolve,eq]

theorem relative {off base size rel : Int} (reg index : Word)
    (hit : xFrameOperand (some (base,size)) true off = some rel) :
    resolve (some ((base,size),reg)) off (BitVec.ofInt 64 off + index) =
      reg + (BitVec.ofInt 64 rel + index) := by
  simp only [resolve,hit,Option.isSome_some,↓reduceIte]
  rw [frame_operand] at hit
  change xRelative base size off = some rel at hit
  rw [frame_relative] at hit
  split at hit
  · cases hit
    have splitOff : BitVec.ofInt 64 off =
        BitVec.ofInt 64 (off - base) + BitVec.ofInt 64 base := by
      rw [← BitVec.ofInt_add, Int.sub_add_cancel]
    conv => lhs; rw [splitOff]
    rw [BitVec.add_assoc, BitVec.add_comm (BitVec.ofInt 64 base),
      ← BitVec.add_assoc, BitVec.add_sub_cancel]
  · contradiction

#print axioms agrees
#print axioms selection
#print axioms stable
#print axioms relative
end Placement

/-- Offset is the signed displacement. Scale is independent of access size.
    The sum of offset and scaled index wraps at machine word width. -/
structure Address where
  offset : Int
  index : Reg
  scale : Nat
  frame : Placement
  deriving DecidableEq

namespace Address

def value (a : Address) (x : Word) :=
  BitVec.ofInt 64 a.offset + x * BitVec.ofNat 64 a.scale

def physical (a : Address) (x : Word) := Placement.resolve a.frame a.offset (a.value x)

def encodable (a : Address) :=
  signedOffset a.offset = true ∧ (a.scale = 1 ∨ a.scale = 2 ∨ a.scale = 4 ∨ a.scale = 8)

def displaced (a : Address) (src : Reg) (offset : Int) : Address := { a with offset, index := src }
def scaled (a : Address) (src : Reg) (k : BitVec 8) : Address := { a with index := src, scale := xScale k.toNat }

variable {a : Address} {d : BitVec 32} {k : BitVec 8} {n : Nat} {off : Int}

theorem adjusted (hit : xDisp n a.offset d.toInt a.scale = some off) (src : Reg) (x : Word) :
    (a.displaced src off).value x = a.value (Mir.eval .x86 x (.addImm d)) := by
  rw [x_disp] at hit
  split at hit
  · cases hit
    simp only [displaced, value, Mir.eval, BitVec.signExtend, BitVec.ofInt_add, BitVec.ofInt_mul,
      BitVec.ofInt_natCast, BitVec.add_mul]
    rw [BitVec.add_assoc, BitVec.add_comm (BitVec.ofInt 64 d.toInt * _)]
  · contradiction

theorem displacement_ok (h : a.encodable) (hit : xDisp n a.offset d.toInt a.scale = some off)
    (src : Reg) : (a.displaced src off).encodable := by
  rw [x_disp] at hit
  split at hit
  · rename_i fits
    cases hit
    exact ⟨fits.2.2,h.2⟩
  · contradiction

theorem power (h : recordShift k.toNat = true) :
    (xScale k.toNat = 2 ∨ xScale k.toNat = 4 ∨ xScale k.toNat = 8) ∧
    BitVec.ofNat 64 (xScale k.toNat) = BitVec.twoPow 64 (k.toNat % 64) := by
  rw [record_shift, decide_eq_true_eq] at h
  rcases show k.toNat = 1 ∨ k.toNat = 2 ∨ k.toNat = 3 by omega with h|h|h <;>
    rw [h] <;> decide

theorem shifted (h : recordShift k.toNat = true) (guard : xCanScale a.scale n = true)
    (src : Reg) (x : Word) :
    (a.scaled src k).value x = a.value (Mir.eval .x86 x (.shlImm k)) := by
  rw [x_can_scale, decide_eq_true_eq] at guard
  simp only [scaled, value, guard.1, Mir.eval, Mir.count, (power h).2,
    BitVec.shiftLeft_eq_mul_twoPow]
  simp

theorem scale_ok (h : a.encodable) (guard : recordShift k.toNat = true) (src : Reg) :
    (a.scaled src k).encodable := ⟨h.1,.inr (power guard).1⟩

#print axioms adjusted
#print axioms displacement_ok
#print axioms power
#print axioms shifted
#print axioms scale_ok
end Address
end Optimizer.Mir.X86

namespace Optimizer.Mir.X86
open MirDce Flow Uses Memory

inductive Base where
  | sim | stack
  deriving DecidableEq

abbrev World (E : Type) := (Base → Heap) × E

structure Location where
  base : Base
  area : Area
  deriving DecidableEq

variable {E : Type}

def Location.read (loc : Location) (e : World E) := loc.area.load (e.1 loc.base)

def Location.write (loc : Location) (e : World E) (v : Word) : World E :=
  (fun b => if b = loc.base then loc.area.store (e.1 b) v else e.1 b, e.2)

/-- Sign extension is an architectural property of a qword memory immediate.
    For smaller sizes the store ignores all but the low 8, 16 or 32 bits. -/
def decode (k : Word) := (k.setWidth 32).signExtend 64

inductive Update where
  | assign | and | or
  deriving DecidableEq

def modify (op : Update) (x v : Word) : Word :=
  match op with
  | .assign => v
  | .and => x &&& v
  | .or => x ||| v

def action (op : Update) (loc : Location) (k : Word) (e : World E) : World E × Word :=
  (loc.write e (modify op (loc.read e) (decode k)),0)

inductive Inst (E : Type) where
  | calc (dst : Reg) (expr : Arithmetic.Expr)
  | load (dst : Reg) (loc : Location)
  | store (loc : Location) (src : Reg)
  | direct (op : Update) (loc : Location) (k : Word)
  | indexed (dst : Reg) (addr : Address) (env : Option (Int × Nat)) (access : World E → Word → Word)
  | other (i : Branch.Inst (World E))

def Inst.lower : Inst E → Arithmetic.Inst (World E)
  | .calc d expr => .calc d expr
  | .load d loc => .load d loc.area.width fun e => loc.area.bits (e.1 loc.base)
  | .store loc x => .other (.other (.effect none [x] fun e vs => (loc.write e (vs.headD 0),0)))
  | .direct op loc k => .other (.other (.effect none [] fun e _ => action op loc k e))
  | .indexed d a _ access => .other (.other (.defn d false [a.index] fun e vs =>
    access e (a.physical (vs.headD 0))))
  | .other i => .other i

abbrev Inst.op (i : Inst E) := i.lower.op
abbrev Code (E : Type) := List (Inst E)
abbrev Program (E : Type) := List (Code E)

def lower (p : Program E) := p.map (List.map Inst.lower)
abbrev source (p : Program E) : MirDce.Program (World E) := Arithmetic.source (lower p)
def ops (xs : Code E) := xs.map Inst.op
def body (p : Program E) (b : Nat) := p[b]?.getD []

theorem ops_eq (xs : Code E) : (xs.map Inst.lower).map Arithmetic.Inst.op = ops xs := by
  rw [List.map_map]; rfl

theorem source_eq (p : Program E) : source p = p.map ops := by
  simp only [source, Arithmetic.source_eq, lower, List.map_map, Function.comp_def]
  rfl

theorem block_eq (p : Program E) (b : Nat) :
    block (source p) b = ops (body p b) := by
  rw [source_eq, block, List.getElem?_map, body]
  cases p[b]? <;> rfl

theorem each (p : Program E) (b : Nat) : body p b ∈ p ∨ body p b = [] := by
  by_cases h : b < p.length
  · rw [body,List.getElem?_eq_getElem h]; exact .inl (List.getElem_mem _)
  · right; simp [body,List.getElem?_eq_none (by omega : p.length ≤ b)]

abbrev Scoped (s : Scope) (xs : Code E) := Arithmetic.Cse.Scoped s (xs.map Inst.lower)

theorem scope {g : Graph} {p : Program E} (h : SSA g (source p)) (b : Nat) :
    Scoped (incoming g (source p) b) (body p b) := by
  constructor <;> rw [ops_eq, ← block_eq]
  · exact h.uses b
  · exact h.distinct b
  · exact fun _ m => h.fresh m

theorem split_head {s : Scope} {i : Inst E} {xs : Code E} (h : Scoped s (i :: xs)) :
    (∀ x ∈ ordinary i.op, s x) ∧ (∀ d, destination i.op = some d → ¬s d) ∧
    Scoped (add s i.op) xs :=
  Arithmetic.Cse.Scoped.split (i := i.lower) h

#print axioms source_eq
#print axioms block_eq
#print axioms scope
end Optimizer.Mir.X86

namespace Optimizer.Mir.X86
open MirDce Projected Memory

/- The MIR carries an unsigned word. Instruction selection casts it to
   i32. This relation compares exactly the bits committed to memory. -/
def Low (a : Area) (x y : Word) :=
  ∀ i, i < a.width → x.getLsbD i = y.getLsbD i

def constant (a : Area) (v : Word) : Option Word :=
  if a.size = .x then (if xSign32 v then some v else none)
  else some (v &&& xStoreMask a.width)

theorem masked (a : Area) (v : Word) (h : a.size ≠ .x) :
    Low a (decode (v &&& xStoreMask a.width)) v := by
  intro i hi
  have bit : (xStoreMask a.width).getLsbD i = true ∧ i < 32 := by
    have shape : xStoreMask a.width = (BitVec.allOnes a.width).setWidth 64 := by
      cases a with | mk _ sz => cases sz <;> simp only [Area.width] <;> decide +kernel
    have upper : a.width ≤ 32 := by
      cases a with
      | mk off sz => cases sz <;> simp_all [Area.width,Size.bytes]
    rw [shape,BitVec.getLsbD_setWidth,BitVec.getLsbD_allOnes]
    simp [hi,show i < 64 by omega]; omega
  unfold decode
  rw [BitVec.getLsbD_signExtend, if_pos bit.2,BitVec.getLsbD_setWidth,BitVec.getLsbD_and,bit.1]
  simp [bit.2,show i < 64 by have := bit.2; omega]

theorem encoded {a : Area} {v k : Word} (ok : constant a v = some k) : Low a (decode k) v := by
  unfold constant at ok
  split at ok
  · split at ok
    · rename_i fit
      cases ok
      rw [x_sign32, decide_eq_true_eq] at fit
      change Low a ((v.setWidth 32).signExtend 64) v
      rw [fit]; intro i h; rfl
    · contradiction
  · rename_i small
    cases ok
    exact masked a v small

theorem Location.low {E : Type} (loc : Location) (e : World E) {x y : Word}
    (h : Low loc.area x y) : loc.write e x = loc.write e y := by
  unfold Location.write
  refine Prod.ext ?_ rfl
  funext b
  change (if b = loc.base then _ else _) = (if b = loc.base then _ else _)
  split
  · funext i
    simp only [Area.store]
    split
    · rename_i hit
      unfold Area.contains at hit
      rw [Area.span] at hit
      exact h _ (by omega)
    · rfl
  · rfl

#print axioms masked
#print axioms encoded
#print axioms Location.low
end Optimizer.Mir.X86

namespace Optimizer.Mir.X86.Store
open MirDce Flow Uses Arithmetic.Constants

variable {E : Type} {p : Program E} {t : Table} {s : Scope} {r : File}

def changes (t : Table) (loc : Location) (x : Reg) :=
  (t x).bind (constant loc.area)

def rewrite (t : Table) : Inst E → Inst E
  | .store loc x =>
    match changes t loc x with
    | some k => .direct .assign loc k
    | none => .store loc x
  | i => i

def written (t : Table) : Inst E → Option Reg
  | .store loc x => (changes t loc x).map (fun _ => x)
  | _ => none

def update (t : Table) (p : Program E) := p.map (List.map (rewrite t))

theorem same (i : Inst E) (ok : Arithmetic.Available (facts t) (ordinary i.op) r)
    (e : World E) (snap : File) :
    MirDce.step snap (rewrite t i).op (e,r) = MirDce.step snap i.op (e,r) := by
  cases i <;> try rfl
  case store loc x =>
    rw [rewrite]
    split
    · rename_i k hit
      obtain ⟨v, known, encoded⟩ := Option.bind_eq_some_iff.mp hit
      have eq := ok x List.mem_cons_self _ known
      have low := X86.encoded encoded
      change (loc.write e (decode k), MirDce.write r none 0) =
        (loc.write e (r x), MirDce.write r none 0)
      rw [loc.low e low,eq]
    · rfl

theorem body_eq (t : Table) (p : Program E) (b : Nat) :
    block (source (update t p)) b = ops ((body p b).map (rewrite t)) := by
  rw [block_eq,body,update,List.getElem?_map,body]
  cases p[b]? <;> rfl

theorem member {b : Nat} (p : Program E) :
    (body p b).map Inst.lower ⊆ (lower p).flatten := by
  rcases each p b with hit | eq
  · exact fun _ m => List.mem_flatten.mpr ⟨_,List.mem_map_of_mem hit,m⟩
  · simp [eq]

theorem execute {xs : Code E} {g : Graph} (ok : Arithmetic.Invariant g (lower p) (facts t))
    (args : Defined s (ops xs)) (m : xs.map Inst.lower ⊆ (lower p).flatten)
    (init : Arithmetic.Have (facts t) s r) (e : World E) (snap : File) :
    exec snap (ops (xs.map (rewrite t))) (e,r) = exec snap (ops xs) (e,r) := by
  induction xs generalizing s e r with
  | nil => rfl
  | cons i xs ih =>
    have ready : Arithmetic.Available (facts t) (ordinary i.op) r := fun x h => init _ (args.1 _ h)
    have next := Arithmetic.advance (ok.inst i.lower (m List.mem_cons_self)) init ready e snap
    rw [List.map_cons,ops,List.map_cons,ops,List.map_cons,exec_cons,exec_cons snap i.op,same i ready]
    exact ih args.2 (fun _ hit => m (List.mem_cons_of_mem _ hit)) next _

#print axioms same
#print axioms body_eq
#print axioms execute
end Optimizer.Mir.X86.Store

namespace Optimizer.Mir.X86.Store
open MirDce Flow Uses Arithmetic.Constants Projected

variable {E : Type}

def erased (t : Table) (p : Program E) := p.flatten.filterMap (written t)
def decrement (d : Reg) (n : Nat) (x : Reg) := if x = d then xDecrement n else n
def counts (t : Table) (p : Program E) (d : Reg) :=
  (erased t p).foldl (decrement d) ((used (source p)).count d)

theorem step_inputs (t : Table) (i : Inst E) :
    reads i.op = (written t i).toList ++ reads (rewrite t i).op := by
  cases i <;> try rfl
  case store loc x =>
    rw [rewrite,written]
    cases changes t loc x <;> rfl

theorem split (t : Table) (xs : Code E) (d : Reg) :
    ((ops xs).flatMap reads).count d =
      (xs.filterMap (written t)).count d + ((ops (xs.map (rewrite t))).flatMap reads).count d := by
  induction xs with
  | nil => rfl
  | cons i xs ih =>
    simp only [ops,List.map_cons,List.flatMap_cons,List.filterMap_cons] at *
    rw [step_inputs t i,List.count_append,ih]
    cases written t i <;> simp [List.count_cons] <;> (try split) <;> omega

theorem partition (t : Table) (p : Program E) (d : Reg) :
    (used (source p)).count d = (erased t p).count d + (used (source (update t p))).count d := by
  induction p with
  | nil => rfl
  | cons xs p ih =>
    have head := split t xs d
    simp only [used, source_eq, update, erased,List.map_cons,List.flatten_cons,List.flatMap_append,
      List.count_append,List.filterMap_append] at ih ⊢
    omega

/-- Every decrement has positive credit. The count vector at the
    next iteration still accounts for all unvisited store sources. -/
theorem consume (d : Reg) (base : Nat) (xs : List Reg) :
    xs.foldl (decrement d) (xs.count d + base) = base ∧
    ∀ pre post, xs = pre ++ d :: post →
      pre.foldl (decrement d) (xs.count d + base) > 0 := by
  have eq (ys : List Reg) (n : Nat) : ys.foldl (decrement d) (ys.count d + n) = n := by
    induction ys with
    | nil => simp
    | cons x ys ih =>
      rw [List.foldl_cons,decrement]
      by_cases h : x = d
      · subst x
        rw [if_pos rfl, x_decrement,List.count_cons_self,
          show ys.count d + 1 + n - 1 = ys.count d + n by omega]
        exact ih
      · rw [if_neg h,List.count_cons_of_ne h]
        exact ih
  refine ⟨eq _ _,?_⟩
  rintro pre post rfl
  rw [List.count_append,Nat.add_assoc,eq,List.count_cons_self]
  omega

theorem exact_count (t : Table) (p : Program E) (d : Reg) :
    counts t p d = (used (source (update t p))).count d := by
  rw [counts,partition]
  exact (consume _ _ _).1

#print axioms step_inputs
#print axioms partition
#print axioms consume
#print axioms exact_count
end Optimizer.Mir.X86.Store

namespace Optimizer.Mir.X86.Store
open MirDce Projected

variable {E : Type} {p : Program E} {n : Reg → Nat}

def retain (n : Reg → Nat) : Inst E → Bool
  | .calc d (.literal _) => !xPrune (n d)
  | _ => true

def cleanup (changed : Bool) (n : Reg → Nat) (p : Program E) :=
  if changed then p.map (List.filter (retain n)) else p

theorem references (n : Reg → Nat) (xs : Code E) :
    (ops (xs.filter (retain n))).flatMap reads = (ops xs).flatMap reads := by
  induction xs with
  | nil => rfl
  | cons i xs ih =>
    rw [List.filter_cons]
    split
    · change reads i.op ++ (ops (xs.filter (retain n))).flatMap reads =
        reads i.op ++ (ops xs).flatMap reads
      rw [ih]
    · rename_i no
      unfold retain at no
      split at no
      · exact ih
      · contradiction

theorem reads_eq (change : Bool) (n : Reg → Nat) (p : Program E) :
    used (source (cleanup change n p)) = used (source p) := by
  cases change with
  | false => rfl
  | true =>
    induction p with
    | nil => rfl
    | cons xs p ih =>
      simp only [cleanup,↓reduceIte,used,source_eq,List.map_cons,List.flatten_cons,
        List.flatMap_append] at ih ⊢
      rw [references,ih]

theorem sweep_eq (ok : ∀ d, n d = (used (source p)).count d) (change : Bool) :
    sweep (source (cleanup change n p)) = sweep (source p) := by
  rw [sweep, reads_eq, sweep]
  cases change with
  | false => rfl
  | true =>
    let u := used (source p)
    have same (xs : Code E) : (ops (xs.filter (retain n))).filter (keep u) = (ops xs).filter (keep u) := by
      induction xs with
      | nil => rfl
      | cons i xs ih =>
        rw [List.filter_cons]
        split
        · simp only [ops,List.map_cons,List.filter_cons] at ih ⊢; rw [ih]
        · rename_i no
          unfold retain at no
          split at no
          · rename_i d k
            have miss : d ∉ u := by simpa [x_prune,ok,u,List.count_eq_zero] using no
            change _ = List.filter _ (Inst.op (.calc d (.literal k)) :: ops xs)
            rw [List.filter_cons, if_neg]
            · exact ih
            · exact fun h => miss (List.contains_iff_mem.mp h)
          · contradiction
    change (source _).map (List.filter (keep u)) = (source p).map (List.filter (keep u))
    simp only [source_eq, cleanup,↓reduceIte,List.map_map]
    exact List.map_congr_left fun xs _ => same xs

theorem all_uses {F : Type} (q : MirDce.Program F) (pc : F → Nat) :
    trace pc (sweep q) = trace pc q := by
  have closed : Closed q.flatten (used q) :=
    fun i hi _ _ hk => List.mem_flatMap.mpr ⟨i,hi,hk⟩
  funext k s
  exact prune_sound pc q _ closed k s.1 s.2 s.2 (fun _ _ => rfl)

theorem cleanup_ok (ok : ∀ d, n d = (used (source p)).count d) (change : Bool)
    (pc : World E → Nat) :
    trace pc (source (cleanup change n p)) = trace pc (source p) := by
  rw [← all_uses (source (cleanup _ _ _)), sweep_eq ok, all_uses]

#print axioms references
#print axioms reads_eq
#print axioms sweep_eq
#print axioms cleanup_ok
end Optimizer.Mir.X86.Store

namespace Optimizer.Mir.X86.Store
open MirDce Flow Uses Arithmetic.Constants

variable {E : Type} {p : Program E} {t : Table} {g : Graph}
  {c : Control (World E)} {e : World E} {r : File}

theorem step (ssa : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (ok : Arithmetic.Invariant g (lower p) (facts t))
    (init : Arithmetic.Good (facts t) g (lower p) c (e,r)) :
    let z := exec r (block (source p) (c.pc e)) (e,r)
    exec r (block (source (update t p)) (c.pc e)) (e,r) = z ∧
    Arithmetic.Good (facts t) g (lower p) c z := by
  have unchanged : Arithmetic.Correct (facts t) id :=
    ⟨fun _ => List.Subset.refl _, fun _ _ _ => rfl⟩
  refine ⟨?_, (Arithmetic.simulate ssa ctrl ok (unchanged.rewrites _) init).2⟩
  rw [body_eq, block_eq]
  by_cases h : c.pc e < (source p).length
  · have uses := ssa.uses (c.pc e)
    rw [block_eq] at uses
    exact execute ok uses (member p) (init h).2.1 _ _
  · rw [source_eq,List.length_map] at h
    simp [body,List.getElem?_eq_none (by omega : p.length ≤ c.pc e)]

theorem all_inputs (ssa : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (entry : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (update (seeds .x86 (lower p)) p)) n (e,r) = trace c.pc (source p) n (e,r) := by
  have ok := Arithmetic.Constants.seed_facts .x86 (p := lower p) ssa
  have init : Arithmetic.Good (facts (seeds .x86 (lower p))) g (lower p) c (e,r) := by
    intro _
    simp only [Control.legal, entry.2, entry.1]
    exact ⟨trivial, (fun d m => ok.inputs d (m _ .first) _),
      fun d m _ defn => False.elim (ssa.inputs _ (Arithmetic.defined_in defn) (m _ .first))⟩
  clear entry
  induction n generalizing e r with
  | zero => rfl
  | succ n ih =>
    obtain ⟨same, next⟩ := step ssa ctrl ok init
    unfold block at same
    simp only [trace, same]
    exact congrArg (List.cons _) (ih _ next)

#print axioms step
#print axioms all_inputs
end Optimizer.Mir.X86.Store

namespace Optimizer.Mir.X86
open MirDce Memory Projected

inductive Logic where
  | and (k : Word)
  | and32 (k : BitVec 32)
  | or (k : Word)
  deriving DecidableEq

namespace Logic

def rhs : Logic → Rhs
  | .and k => .andImm k
  | .and32 k => .andImm32 k
  | .or k => .orImm k

def imm : Logic → Word
  | .and k | .or k => k
  | .and32 k => k.setWidth 64

def flags : Logic → Bool × Bool
  | .and _ => xFlags 0
  | .and32 _ => xFlags 1
  | .or _ => xFlags 2

def op (u : Logic) := if xStoreOr u.flags.1 then Update.or else Update.and

def encode (u : Logic) (a : Area) : Option Word :=
  let k := u.imm &&& xUpdateMask a.width
  if xReject a.width u.flags.2 k then none else some k

theorem positive {k : Word} (le : k.toNat ≤ 2147483647) : decode k = k := by
  have small : (k.setWidth 32).toNat = k.toNat := by
    rw [BitVec.toNat_setWidth,Nat.mod_eq_of_lt (by omega)]
  rw [decode,BitVec.signExtend,BitVec.toInt_eq_toNat_of_lt (by omega),small,
    BitVec.ofInt_natCast,BitVec.ofNat_toNat,BitVec.setWidth_eq]

variable {a : Area} {u : Logic} {k : Word}

theorem low (h : u.encode a = some k) : Low a (decode k) u.imm := by
  unfold encode at h
  dsimp only at h
  split at h
  · contradiction
  · rename_i fits
    cases h
    by_cases qword : a.size = .x
    · have width : a.width = 64 := by rw [Area.width,qword]; rfl
      have full : xUpdateMask a.width = BitVec.allOnes 64 := by rw [width]; decide
      rw [width, show xUpdateMask 64 = BitVec.allOnes 64 by decide, BitVec.and_allOnes] at fits
      rw [full, BitVec.and_allOnes]
      have eq : decode u.imm = u.imm := by
        cases flag : u.flags.2
        · simpa [x_reject, flag,x_sign32,decode] using fits
        · apply positive
          simpa [x_reject,flag] using fits
      rw [eq]; intro _ _; rfl
    · rw [x_update_mask, ← x_store_mask]
      exact masked _ _ qword

theorem correct (h : u.encode a = some k) (v : Word) :
    Low a (modify u.op v (decode k)) (Mir.eval .x86 v u.rhs) := by
  intro i hi
  have bit := low h i hi
  cases u <;>
    simp only [op,flags,xFlags,x_store_or,modify,rhs,imm,Mir.eval,BitVec.zeroExtend,
      BitVec.getLsbD_and,BitVec.getLsbD_or,Bool.false_eq_true,↓reduceIte] at * <;>
    rw [bit]

#print axioms positive
#print axioms low
#print axioms correct
end Logic
end Optimizer.Mir.X86
