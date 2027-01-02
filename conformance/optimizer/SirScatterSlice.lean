import SirScatterSelector
import SirStoreForward

namespace Optimizer.Sir.Execution.Scatter.Source
open Typed Exact Match Projected.Scatter.Slices
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

variable {m b off w : Nat}

theorem covered (test : missing (masked p (alignMask (lowMask w) off))
    (alignMask (lowMask w) off) = false) (small : j < w) :
    p.testBit (off+j) = true := by
  simp only [missing,bne_eq_false_iff_eq,masked] at test
  have h : (alignMask (lowMask w) off).testBit (off+j) = true := by
    rw [alignMask,Nat.testBit_shiftLeft,lowMask,Nat.shiftLeft_eq,Nat.one_mul]
    simp [Nat.testBit_two_pow_sub_one,small]
  have eq := congrArg (fun z => Nat.testBit z (off+j)) test
  simpa [Nat.testBit_and,h] using eq

theorem ones {v : Word m} (known : Known v p) (hit : p.testBit i = true) :
    i < m ∧ unpack v i = ⟨true,false⟩ := by
  refine ⟨?_,?_⟩
  · apply Nat.lt_of_not_ge
    intro high
    have upper := Nat.lt_of_lt_of_le known.bound (Nat.pow_le_pow_right (by decide) high)
    rw [Nat.testBit_lt_two_pow upper] at hit
    contradiction
  · rw [← known.2,BitVec.testBit_toNat] at hit
    simp [unpack,known.1,hit]

theorem ident_bit (v : Word m) (sg : Bool) (src : i < m) (dst : i < n) :
    unpack (castWord n sg v) i = unpack v i := by
  unfold castWord
  split <;> simp only [unpack,BitVec.getLsbD_setWidth,BitVec.getLsbD_signExtend,
    if_pos src,decide_eq_true dst,Bool.true_and]

theorem trim_bit (v : Word m) (dst : i < n) :
    unpack (Alu.trim n v) i = unpack v i := by simp [Alu.trim,unpack,dst]

theorem shr_bit (v : Word m) {d : Word b} (sg : Bool)
    (amt : Known d p) (src : i+p < m) (dst : i < n) :
    unpack (Alu.shifted .right sg n v d) i = unpack v (i+p) := by
  rw [Alu.shifted,trim_bit _ dst]
  have range : i+p < max m n := by omega
  simp [SV.shiftWord,SV.byCount,amt.1,amt.2,Alu.trim,unpack,range,Nat.add_comm p i]

theorem band_bit (v : Word m) (z : Word b) (sg : Bool)
    (left : i < m) (dst : i < n) :
    let a := unpack v i
    let c := unpack z i
    let out := unpack (Alu.eval .band sg n v z) i
    (a.mask = false → c = ⟨true,false⟩ → out = a) ∧
    (c.mask = false → a = ⟨true,false⟩ → out = c) := by
  dsimp only [Alu.eval,Alu.Numeric.word]
  have mid : i < Alu.size m b n := by unfold Alu.size; omega
  rw [trim_bit _ dst,← ident_bit v sg left mid,← trim_bit z mid]
  generalize castWord (Alu.size m b n) sg v = x
  generalize Alu.trim (Alu.size m b n) z = y
  simp [unpack,SV.andWord]
  grind
#print axioms covered
#print axioms ones
#print axioms ident_bit
#print axioms trim_bit
#print axioms shr_bit
#print axioms band_bit
end Optimizer.Sir.Execution.Scatter.Source

namespace Optimizer.Sir.Execution.Scatter.Source
open Typed Exact Match Projected.Scatter.Slices
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

/-- A failed checked operation rejects the lane. Other instructions
    terminate a successful search at the current slice. -/
inductive Direction where
  | abort | stop | follow (r off : Nat)

def checkMask (n off r p : Nat) : Direction :=
  let need := alignMask (lowMask n) off
  if missing (masked p need) need then .abort else .follow r off

def binary (limit : Nat) (l : Typed.Layout u false) (n off x y : Nat) (op : IntegerOp) :
    Direction :=
  if shiftTag && op.val == .Shr then
    match query l y with
    | some p => if p ≤ limit ∧ moved off p ≤ limit then .follow x (moved off p) else .abort
    | none => .abort
  else if andTag && op.val == .And then
    match query l x, query l y with
    | some p, none => checkMask n off y p
    | none, some p => checkMask n off x p
    | _, _ => .stop
  else .stop

def nextStep (limit : Nat) (l : Typed.Layout u false) (n off r : Nat) : Direction :=
  match expr l r with
  | some (.slice i k) =>
    if enough (u.code.width r) n then
      if advance off k ≤ limit then .follow i (advance off k) else .abort
    else .stop
  | some (.unary .ident i) => .follow i off
  | some (.binary op x y) => binary limit l n off x y op
  | _ => .stop

variable {off atBit : Nat}

def Transfers (a : SSA.Set) (s : Frame u.code.width) (n r off i atBit : Nat) :=
  a i ∧ ∀ j < n, atBit+j < u.code.width i → (unpack (s.regs i) (atBit+j)).mask = false →
    unpack (s.regs r) (off+j) = unpack (s.regs i) (atBit+j)

theorem binary_ok {op : IntegerOp} (env : l.Available a s) (use : a r)
    (row : expr l r = some (.binary op x y)) (bound : off+n ≤ u.code.width r)
    (go : binary limit l n off x y op = .follow i atBit) :
    Transfers (u := u) a s n r off i atBit := by
  obtain ⟨eq,args⟩ := active env use row
  have ax := args x List.mem_cons_self
  have ay := args y (by simp [Expr.uses])
  simp only [binary,shiftTag,andTag,Bool.true_and,beq_iff_eq] at go
  split at go
  · next h =>
      obtain rfl := Subtype.ext (show op.val = (⟨.Shr,by decide⟩ : IntegerOp).val from h)
      cases amt : query l y with
      | none => simp [amt] at go
      | some p =>
        simp only [amt,moved] at go
        split at go <;> try contradiction
        injection go with reg eqOff; subst i; subst atBit
        refine ⟨ax,fun j small range _ => ?_⟩
        rw [eq]
        change unpack (Alu.shifted .right (l.config.signed x) (u.code.width r) (s.regs x) (s.regs y)) (off+j) = _
        rw [shr_bit _ _ (Exact.available env ay amt) (by omega) (by omega),
          show off+j+p = off+p+j by omega]
  · split at go <;> try contradiction
    next h =>
      obtain rfl := Subtype.ext (show op.val = (⟨.And,by decide⟩ : IntegerOp).val from h)
      cases hx : query l x <;> cases hy : query l y <;>
        simp only [hx,hy,checkMask] at go <;> try contradiction
      · split at go <;> try contradiction
        next keep =>
          injection go with reg eqOff; subst i; subst atBit
          refine ⟨ax,fun j small range clear => ?_⟩
          rw [eq]
          obtain ⟨_,one⟩ := ones (Exact.available env ay hy) (covered (Bool.eq_false_iff.mpr keep) small)
          exact (band_bit (s.regs x) (s.regs y) (l.config.signed x) range
            (show off+j < u.code.width r by omega)).1 clear one
      · split at go <;> try contradiction
        next keep =>
          injection go with reg eqOff; subst i; subst atBit
          refine ⟨ay,fun j small _ clear => ?_⟩
          rw [eq]
          obtain ⟨range,one⟩ := ones (Exact.available env ax hx) (covered (Bool.eq_false_iff.mpr keep) small)
          exact (band_bit (s.regs x) (s.regs y) (l.config.signed x) range
            (show off+j < u.code.width r by omega)).2 clear one
#print axioms binary_ok
end Optimizer.Sir.Execution.Scatter.Source

namespace Optimizer.Sir.Execution.Scatter.Source
open Typed Exact Match Projected.Scatter.Slices
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

variable {off atBit : Nat}

theorem step_ok (env : l.Available a s) (use : a r) (bound : off+n ≤ u.code.width r)
    (go : nextStep limit l n off r = .follow i atBit) :
    Transfers (u := u) a s n r off i atBit := by
  cases h : expr l r with
  | none => simp [nextStep,h] at go
  | some row =>
    obtain ⟨eq,args⟩ := active env use h
    cases row <;> simp only [nextStep,h] at go <;> try contradiction
    case unary op x =>
      cases op <;> try contradiction
      injection go with reg eqOff; subst i; subst atBit
      refine ⟨args x List.mem_cons_self,fun j small inner _ => ?_⟩
      rw [eq]
      exact ident_bit (s.regs x) (l.config.signed x) inner (by omega)
    case binary => exact binary_ok env use h bound go
    case slice x k =>
      split at go <;> try contradiction
      split at go <;> try contradiction
      injection go with reg eqOff; subst i; subst atBit
      refine ⟨args x List.mem_cons_self,fun j small _ _ => ?_⟩
      rw [eq,Expr.eval,Packing.cut_bit _ _ (by omega),advance]
      congr 1
      omega

abbrev Slice := Nat × Nat

def finish (limit : Nat) (_l : Typed.Layout u false) (n r off : Nat) : Option Slice :=
  if off+n ≤ limit ∧ fits (off+n) (u.code.width r) then some (r,off) else none

def resolve (limit : Nat) (l : Typed.Layout u false) (n : Nat)
    (xs : List Nat) (r off : Nat) : Option Slice :=
  if _mem : r ∈ xs then
    if off+n > limit ∨ past (off+n) (u.code.width r) then none else
    match nextStep limit l n off r with
    | .abort => none
    | .stop => finish limit l n r off
    | .follow i k => resolve limit l n (remove xs r) i k
  else finish limit l n r off
termination_by xs.length
decreasing_by exact shorter _mem

def low (limit : Nat) (l : Typed.Layout u false) (n r : Nat) :=
  resolve limit l n (unseen l) r Projected.Scatter.Slices.initial

def Located (a : SSA.Set) (s : Frame u.code.width) (n r off : Nat) (base : Slice) :=
  a base.1 ∧ off+n ≤ u.code.width r ∧ base.2+n ≤ u.code.width base.1 ∧
    ((s.regs base.1).mask = 0 → ∀ j < n,
      unpack (s.regs r) (off+j) = unpack (s.regs base.1) (base.2+j))

variable {base : Slice}

theorem finish_ok (s : Frame u.code.width) (use : a r) (hit : finish limit l n r off = some base) :
    Located (u := u) a s n r off base := by
  simp [finish,fits] at hit
  obtain ⟨⟨_,bound⟩,rfl⟩ := hit
  exact ⟨use,bound,bound,fun _ _ _ => rfl⟩

theorem resolve_ok {r off : Nat} (env : l.Available a s) (xs : List Nat) (use : a r)
    (hit : resolve limit l n xs r off = some base) :
    Located (u := u) a s n r off base := by
  rw [resolve.eq_def] at hit
  split at hit
  · split at hit <;> try contradiction
    next bound =>
      simp [past] at bound
      cases action : nextStep limit l n off r with
      | abort => simp [action] at hit
      | stop => rw [action] at hit; exact finish_ok _ use hit
      | follow i k =>
        rw [action] at hit
        obtain ⟨arg,step⟩ := step_ok env use bound.2 action
        obtain ⟨active,inner,outer,bits⟩ := resolve_ok env (remove xs r) arg hit
        refine ⟨active,bound.2,outer,fun clear j small => ?_⟩
        have h := bits clear j small
        exact (step j small (by omega) (by rw [h]; simp [unpack,clear])).trans h
  · exact finish_ok _ use hit
termination_by xs.length
decreasing_by apply shorter; assumption
#print axioms step_ok
#print axioms finish_ok
#print axioms resolve_ok
end Optimizer.Sir.Execution.Scatter.Source

namespace Optimizer.Sir.Execution.Scatter.Source
open Typed Exact Match Projected.Scatter.Slices
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

variable {base : Slice} {key : Key} {c v f : Nat}

theorem low_ok (env : l.Available a s) (use : a r) (range : low limit l n r = some base)
    (clear : (s.regs base.1).mask = 0) :
    Alu.trim n (s.regs r) = Sccp.cut n base.2 (s.regs base.1) := by
  have bits := (resolve_ok env (unseen l) use range).2.2.2 clear
  apply Partial.same_word
  intro j small
  rw [trim_bit _ small,Packing.cut_bit _ _ small]
  simpa [Projected.Scatter.Slices.initial] using bits j small

structure Choice where
  gate : Option Nat
  test : Key
  value : Nat
  base : Slice
  deriving DecidableEq, Repr

def gateClear (s : Frame u.code.width) (g : Option Nat) :=
  ∀ r ∈ g, (s.regs r).mask = 0

def gateBit (s : Frame u.code.width) (g : Option Nat) :=
  g.map fun r => (s.regs r).payload != 0

def Clear (s : Frame u.code.width) (m : Choice) :=
  (s.regs m.test.selector).mask = 0 ∧ (s.regs m.base.1).mask = 0 ∧ gateClear (u := u) s m.gate

def laneWord (s : Frame u.code.width) (n : Nat) (m : Choice) :=
  Group.sourceLane (gateBit (u := u) s m.gate) (s.regs m.test.selector).payload
    m.test.literal (Alu.trim n (s.regs m.value)) (Sccp.cut n m.base.2 (s.regs m.base.1))

def Correct (a : SSA.Set) (s : Frame u.code.width) (n r : Nat) (m : Choice) :=
  (∀ i ∈ m.gate, a i) ∧ a m.test.selector ∧ a m.value ∧ a m.base.1 ∧
  u.code.width m.value = n ∧ m.test.literal < 2^u.code.width m.test.selector ∧
  m.base.2+n ≤ u.code.width m.base.1 ∧
  (Clear (u := u) s m → Alu.trim n (s.regs r) = laneWord (u := u) s n m)

theorem mux_ok (env : l.Available a s) (use : a r) (width : u.code.width r = n)
    (found : expr l r = some (.mux c v f)) :
    a c ∧ a v ∧ a f ∧ u.code.width v = n ∧ u.code.width f = n ∧
    Alu.trim n (s.regs r) = mux (s.regs c) (Alu.trim n (s.regs v)) (Alu.trim n (s.regs f)) := by
  obtain ⟨eq,args⟩ := active env use found
  obtain ⟨fit,_⟩ := line_of_def found
  change u.code.width v = _ ∧ u.code.width f = _ at fit
  refine ⟨args c List.mem_cons_self,args v (by simp [Expr.uses]),args f (by simp [Expr.uses]),
    fit.1.trans width,fit.2.trans width,?_⟩
  rw [← width,Alu.same,eq]
  rfl

theorem simple_ok (env : l.Available a s) (use : a r) (width : u.code.width r = n)
    (found : expr l r = some (.mux c v f)) (eq : equality? limit l c = some key)
    (src : low limit l n f = some base) :
    Correct (u := u) a s n r ⟨none,key,v,base⟩ := by
  obtain ⟨ac,av,af,vw,_,out⟩ := mux_ok env use width found
  obtain ⟨sel,fit,_⟩ := equality_ok env ac eq
  obtain ⟨root,_,bound,_⟩ := resolve_ok env (unseen l) af src
  refine ⟨by simp,sel,av,root,vw,fit,bound,?_⟩
  rintro ⟨clear,zero,_⟩
  obtain ⟨known,value⟩ := observed env ac eq clear
  rw [out,low_ok env af src zero]
  simp only [laneWord,gateBit,Option.map_none,Group.sourceLane,Group.guarded,Group.test_eq fit,
    Group.mux_bit]
  simp [mux,known]
  grind

theorem gated_ok {d inner b : Nat} (env : l.Available a s) (use : a r)
    (width : u.code.width r = n) (outer : expr l r = some (.mux d inner b))
    (found : expr l inner = some (.mux c v f)) (eq : equality? limit l c = some key)
    (src : low limit l n f = some base) (alt : low limit l n b = some base) :
    Correct (u := u) a s n r ⟨some d,key,v,base⟩ := by
  obtain ⟨ad,av,ab,iw,_,out⟩ := mux_ok env use width outer
  obtain ⟨_,sel,val,root,vw,fit,bound,ih⟩ := simple_ok env av iw found eq src
  refine ⟨by simpa using ad,sel,val,root,vw,fit,bound,?_⟩
  rintro ⟨clear,zero,gate⟩
  have known := gate d (by simp)
  rw [out,low_ok env ab alt zero,ih ⟨clear,zero,by simp [gateClear]⟩]
  simp only [laneWord,gateBit,Option.map_some,Group.sourceLane,Group.guarded,Group.mux_bit,
    Option.map_none]
  simp [mux,known]
#print axioms low_ok
#print axioms mux_ok
#print axioms simple_ok
#print axioms gated_ok
end Optimizer.Sir.Execution.Scatter.Source

namespace Optimizer.Sir.Execution.Scatter.Source
open Typed Exact Match Projected.Scatter.Slices
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

def guarded? (limit : Nat) (l : Typed.Layout u false) (n d inner b : Nat) : Option Choice := do
  let .mux c v f ← expr l inner | none
  let key ← equality? limit l c
  let inside ← low limit l n f
  let outside ← low limit l n b
  if sameBase inside outside && acceptGuard (u.code.width v) n then
    some ⟨some d,key,v,inside⟩
  else none

def direct? (limit : Nat) (l : Typed.Layout u false) (n c v f : Nat) : Option Choice := do
  let key ← equality? limit l c
  let base ← low limit l n f
  if rejectDirect (u.code.width v) n then none else some ⟨none,key,v,base⟩

/-- The guarded case has priority. A matched key that fails the
    conversion to u64 rejects the lane without retrying the direct case.
    The cost model can charge either mux without changing its value. -/
def lane? (limit : Nat) (l : Typed.Layout u false) (n r : Nat) : Option Choice := do
  let .mux c v f ← expr l r | none
  let m ← guarded? limit l n c v f <|> direct? limit l n c v f
  if m.test.literal < 2^64 then some m else none

variable {m : Choice} {d inner b : Nat}

theorem guarded_match (env : l.Available a s) (use : a r) (width : u.code.width r = n)
    (outer : expr l r = some (.mux d inner b))
    (hit : guarded? limit l n d inner b = some m) : Correct (u := u) a s n r m := by
  cases row : expr l inner with
  | none => simp [guarded?,row] at hit
  | some e =>
    cases e <;> simp [guarded?,row,sameBase,Option.bind_eq_some_iff] at hit
    obtain ⟨_,eq,_,_,src,_,_,alt,⟨⟨rfl,rfl⟩,_⟩,rfl⟩ := hit
    exact gated_ok env use width outer row eq src alt

theorem direct_match (env : l.Available a s) (use : a r) (width : u.code.width r = n)
    (outer : expr l r = some (.mux d inner b))
    (hit : direct? limit l n d inner b = some m) : Correct (u := u) a s n r m := by
  simp [direct?,Option.bind_eq_some_iff] at hit
  obtain ⟨_,eq,_,_,src,_,rfl⟩ := hit
  exact simple_ok env use width outer eq src

theorem all_lanes (env : l.Available a s) (use : a r) (width : u.code.width r = n)
    (hit : lane? limit l n r = some m) :
    m.test.literal < 2^64 ∧ Correct (u := u) a s n r m := by
  cases outer : expr l r with
  | none => simp [lane?,outer] at hit
  | some e =>
    cases e <;> simp [lane?,outer,Option.bind_eq_some_iff] at hit
    case mux d inner b =>
      obtain ⟨choice,bound⟩ := hit
      refine ⟨bound,?_⟩
      rcases choice with hit | ⟨_,hit⟩
      · exact guarded_match env use width outer hit
      · exact direct_match env use width outer hit
#print axioms guarded_match
#print axioms direct_match
#print axioms all_lanes
end Optimizer.Sir.Execution.Scatter.Source
