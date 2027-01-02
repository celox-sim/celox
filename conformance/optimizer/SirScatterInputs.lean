import SirScatterCfg

namespace Optimizer.Sir.Execution.Scatter.Dependencies
open SSA Dce Typed Match Recognize Source
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set}
  {i j r x y n limit off : Nat} {q : Ladder} {key : Key} {m : Choice} {parts : List Nat}

/-- Closed under dependencies of recognized definitions. This is purely
    syntactic and applies even when the store is dynamically unreachable. -/
def Closed (l : Typed.Layout u false) (a : SSA.Set) :=
  ∀ r, a r → ∀ e, expr l r = some e → ∀ x ∈ e.uses, a x

theorem row {e : Expr} (found : expr l r = some e) :
    ∃ i ∈ instructions u, (info i).dst = some r ∧ required i = e.uses := by
  obtain ⟨h,m⟩ := Exact.line_of_def found
  exact ⟨_,Typed.Layout.member m,Line.expr_dst ..,Expr.operands_eq e h⟩

theorem walk_inside {next : Nat → Option Nat}
    (step : ∀ r i, a r → next r = some i → a i) (xs : List Nat) (r : Nat) (use : a r) :
    a (walk next xs r) := by
  rw [walk.eq_def]
  split
  · cases act : next r with
    | none => exact use
    | some i => exact walk_inside step (remove xs r) i (step r i use act)
  · exact use
termination_by xs.length
decreasing_by apply shorter; assumption

theorem canonical_inside (h : Closed l a) (use : a r) : a (canonical limit l r) := by
  apply walk_inside _ _ _ use
  intro r i input hit
  cases src : expr l r with
  | none => simp [nextSelector,src] at hit
  | some e =>
    have args := h r input e src
    cases e <;> simp [nextSelector,src] at hit
    case unary op x =>
      cases op <;> simp at hit
      exact (hit.2 ▸ args x List.mem_cons_self)
    case slice x k => exact hit.2 ▸ args x List.mem_cons_self
    case concat parts =>
      unfold paddedSource at hit
      cases rev : parts.reverse with
      | nil => simp [rev] at hit
      | cons x xs =>
        rw [rev] at hit
        dsimp only at hit
        split at hit <;> try contradiction
        obtain rfl := Option.some.inj hit
        exact args _ (List.mem_reverse.mp (by simp [Expr.uses,rev]))

theorem normalized_inside {k : Nat} (h : Closed l a) (use : a r)
    (hit : normalize limit l r x k = some key) : a key.selector := by
  unfold normalize at hit
  dsimp only at hit
  split at hit <;> try contradiction
  split at hit <;> try contradiction
  obtain rfl := Option.some.inj hit
  exact canonical_inside h use

theorem test_inside (h : Closed l a) (use : a r)
    (hit : equality? limit l r = some key) : a key.selector := by
  have ready : a (stripped l r) := by
    apply walk_inside _ _ _ use
    intro j i ok step
    cases src : expr l j with
    | none => simp [nextAlias,src] at step
    | some e =>
      have args := h j ok e src
      cases e <;> simp [nextAlias,src] at step
      case unary op x => exact step.2 ▸ args x List.mem_cons_self
  cases src : expr l (stripped l r) with
  | none => simp [equality?,src] at hit
  | some e =>
    have args := h _ ready e src
    cases e <;> simp [equality?,src] at hit
    case binary op x y =>
      have sidesOk : sides limit l x y = some key := hit.2
      unfold sides at sidesOk
      split at sidesOk <;> try contradiction
      · exact normalized_inside h (args x List.mem_cons_self) sidesOk
      · exact normalized_inside h (args y (by simp [Expr.uses])) sidesOk
#print axioms row
#print axioms walk_inside
#print axioms canonical_inside
#print axioms normalized_inside
#print axioms test_inside
end Optimizer.Sir.Execution.Scatter.Dependencies

namespace Optimizer.Sir.Execution.Scatter.Dependencies
open SSA Dce Typed Match Recognize Source
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set}
  {i j r x y n limit off : Nat} {q : Ladder} {key : Key} {m : Choice} {parts : List Nat}

variable {atBit : Nat} {base : Slice}

theorem follows {op : IntegerOp}
    (go : binary limit l n off x y op = .follow i atBit) : i = x ∨ i = y := by
  unfold binary at go
  split at go
  · split at go <;> try contradiction
    split at go <;> try contradiction
    exact .inl (Direction.follow.inj go).1.symm
  · split at go <;> try contradiction
    split at go <;> try contradiction
    · simp only [checkMask] at go
      split at go <;> try contradiction
      exact .inr (Direction.follow.inj go).1.symm
    · simp only [checkMask] at go
      split at go <;> try contradiction
      exact .inl (Direction.follow.inj go).1.symm

theorem next_inside (h : Closed l a) (use : a r)
    (go : nextStep limit l n off r = .follow i atBit) : a i := by
  cases src : expr l r with
  | none => simp [nextStep,src] at go
  | some e =>
    have args := h r use e src
    cases e <;> simp only [nextStep,src] at go <;> try contradiction
    case unary op x =>
      cases op <;> try contradiction
      exact (Direction.follow.inj go).1 ▸ args x List.mem_cons_self
    case binary =>
      apply args
      simpa [Expr.uses] using follows go
    case slice x k =>
      split at go <;> try contradiction
      split at go <;> try contradiction
      exact (Direction.follow.inj go).1 ▸ args x List.mem_cons_self

theorem root_inside {r off : Nat} (h : Closed l a) (xs : List Nat) (use : a r)
    (hit : resolve limit l n xs r off = some base) : a base.1 := by
  have last (found : Source.finish limit l n r off = some base) : a base.1 := by
    unfold Source.finish at found
    split at found <;> try contradiction
    obtain rfl := Option.some.inj found
    exact use
  rw [resolve.eq_def] at hit
  split at hit
  · split at hit <;> try contradiction
    cases step : nextStep limit l n off r with
    | abort => simp [step] at hit
    | stop => rw [step] at hit; exact last hit
    | follow i k =>
      rw [step] at hit
      exact root_inside h (remove xs r) (next_inside h use step) hit
  · exact last hit
termination_by xs.length
decreasing_by apply shorter; assumption

def Sources (a : SSA.Set) (m : Choice) :=
  a m.base.1 ∧ a m.value ∧ a m.test.selector ∧ ∀ k ∈ m.gate, a k

theorem lane_inputs (h : Closed l a) (use : a r)
    (hit : lane? limit l n r = some m) : Sources a m := by
  cases outer : expr l r with
  | none => simp [lane?,outer] at hit
  | some e =>
    have args := h r use e outer
    cases e <;> simp [lane?,outer,Option.bind_eq_some_iff] at hit
    case mux d inner b =>
      obtain ⟨choice,_⟩ := hit
      rcases choice with hit | ⟨_,hit⟩
      · cases row : expr l inner with
        | none => simp [guarded?,row] at hit
        | some e =>
          have sub := h _ (args inner (by simp [Expr.uses])) e row
          cases e <;> simp [guarded?,row,Projected.Scatter.Slices.sameBase,Option.bind_eq_some_iff] at hit
          case mux c v f =>
            obtain ⟨_,eq,_,_,src,_,_,_,⟨⟨rfl,rfl⟩,_⟩,rfl⟩ := hit
            exact ⟨root_inside h _ (sub f (by simp [Expr.uses])) src,sub v (by simp [Expr.uses]),
              test_inside h (sub c List.mem_cons_self) eq,by simpa using args d List.mem_cons_self⟩
      · simp [direct?,Option.bind_eq_some_iff] at hit
        obtain ⟨_,eq,_,_,src,_,rfl⟩ := hit
        exact ⟨root_inside h _ (args b (by simp [Expr.uses])) src,args inner (by simp [Expr.uses]),
          test_inside h (args d List.mem_cons_self) eq,by simp⟩
#print axioms follows
#print axioms next_inside
#print axioms root_inside
#print axioms lane_inputs
end Optimizer.Sir.Execution.Scatter.Dependencies

namespace Optimizer.Sir.Execution.Scatter.Dependencies
open SSA Dce Typed Match Recognize Source
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set}
  {i j r x y n limit off : Nat} {q : Ladder} {key : Key} {m : Choice} {parts : List Nat}

variable {width pc : Nat} {facts : Facts} {b : Block u.code.width}

theorem ladder_inputs (h : Closed l a) (used : ∀ r ∈ parts, a r)
    (hit : ladder? l facts limit width parts = some q) :
    2 ≤ width ∧ Sources a q.first := by
  unfold ladder? at hit
  obtain ⟨msb,_,tail⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨lsb,low,rest⟩ := Option.bind_eq_some_iff.mp tail
  dsimp only at rest
  split at rest <;> try contradiction
  next sized =>
    obtain ⟨first,recognized,ok⟩ := Option.bind_eq_some_iff.mp rest
    split at ok <;> try contradiction
    injection ok with eq
    subst q
    simp [Projected.Scatter.Plan.few,Projected.Scatter.Plan.zeroLane,
      Projected.Scatter.Plan.widthMismatch,Projected.Scatter.Plan.groupWidth] at sized
    obtain ⟨rest,eq⟩ := List.head?_eq_some_iff.mp low
    have input : a lsb := used lsb (List.mem_reverse.mp (by rw [eq]; exact List.mem_cons_self))
    have many : 2 ≤ parts.length := by omega
    have nz : 1 ≤ u.code.width msb := by omega
    have product := Nat.mul_le_mul nz many
    exact ⟨by omega,lane_inputs h input recognized⟩

/-- All generated operands were already operands of defining expressions.
    In particular they cannot be used solely by the stores being removed. -/
def Internal (u : FiniteUnit) : SSA.Set := fun r =>
  ∃ j ∈ instructions u, (info j).dst.isSome ∧ r ∈ required j

theorem internal {r : Nat} {e : Expr} (found : expr l r = some e) :
    ∀ d ∈ e.uses, Internal u d := by
  obtain ⟨i,mem,dst,used⟩ := row found
  exact fun d use => ⟨i,mem,by rw [dst]; rfl,used.symm ▸ use⟩

theorem uses_internal (z : Replace.Edit u) :
    2 ≤ u.code.width z.plan.stores.region.packed ∧
    ∀ r ∈ Materialize.arguments z.plan, Internal u r := by
  have ok := recover_ok z.matched
  obtain ⟨_,concat,ladder⟩ := ok.source
  have closed : Closed z.layout (Internal u) := fun _ _ _ e => internal e
  obtain ⟨wide,base,value,selector,gate⟩ := ladder_inputs closed (internal concat) ladder
  refine ⟨Nat.le_trans wide ok.stores.fits,?_⟩
  simp only [Materialize.arguments,Materialize.flagArgs,List.mem_cons,Option.mem_toList]
  rintro r (rfl | rfl | rfl | m)
  · exact base
  · exact value
  · exact selector
  · exact gate r m

theorem prefix_closed (h : Valid u) (hb : u.code.blocks pc = some b)
    {xs ys : List (Instruction u.code.width)} (split : b.instructions = xs ++ ys) :
    Closed l (after (available u pc b.params) xs) := by
  intro r use e found d arg
  obtain ⟨i,m,dst,used⟩ := row found
  have ready : d ∈ required i := used.symm ▸ arg
  rcases use with (param | prev) | localDef
  · exact False.elim (h.parameters hb param m dst)
  · exact .inl (.inr (h.closed hb prev m dst ready))
  · obtain ⟨j,here,hit⟩ := List.mem_filterMap.mp localDef
    have mem : j ∈ instructions u := FiniteUnit.rows_subset hb (fun _ t => t.instructions)
      (by dsimp only; rw [split]; exact List.mem_append_left _ here)
    have nd : (written (instructions u)).Nodup := by
      rw [Copies.written_unit]; exact (List.nodup_append.mp h.unique).2.1
    have eq : i = j := unique_destination nd m mem dst hit
    subst j
    have scope := h.scope hb
    rw [split] at scope
    exact scope.parts.1.uses.input here ready

def point (z : Replace.Edit u) := after (available u z.pc z.original.params) z.pre

theorem ready (h : Valid u) (z : Replace.Edit u) :
    ∀ r ∈ Materialize.arguments z.plan, point z r := by
  have closed : Closed z.layout (point z) := prefix_closed h z.found z.split
  have use : point z z.plan.stores.region.packed := Replace.read_packed h z.found z.matched
  obtain ⟨_,concat,ladder⟩ := (recover_ok z.matched).source
  obtain ⟨_,base,value,selector,gate⟩ := ladder_inputs closed (closed _ use _ concat) ladder
  simp only [Materialize.arguments,Materialize.flagArgs,List.mem_cons,Option.mem_toList]
  rintro r (rfl | rfl | rfl | m)
  · exact base
  · exact value
  · exact selector
  · exact gate r m
#print axioms ladder_inputs
#print axioms internal
#print axioms uses_internal
#print axioms prefix_closed
#print axioms ready
end Optimizer.Sir.Execution.Scatter.Dependencies
