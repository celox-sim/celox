import SirScatterOperations

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

def labelsFor (n : Nat) :=
  Label.dynamic :: Label.suffix :: (List.range n).flatMap fun i => [Label.test i,Label.write i]

theorem member (n : Nat) (l : Label) : l ∈ labelsFor n ↔ fits n l := by
  cases l <;> simp [labelsFor,fits]

def operandsOf (u : FiniteUnit) :=
  u.rows fun _ b => termUses b.term ++ b.instructions.flatMap required

/-- Only the one-bit branch results escape the arithmetic operations.
    The type map on unused names supplies their widths. -/
structure Build (u : FiniteUnit) where
  e : Replace.Edit u
  first : Nat
  temps : Temps e.plan u.code.width first
  fresh : ∀ r ∈ sites u ++ operandsOf u, r < first

namespace Build
variable (z : Build u)

def branch := conditional z.e.plan u.code.width
def count := z.e.plan.partition.peeled.length
def extra := if z.branch then (labelsFor z.count).map (number z.e.top) else []
def keys := z.extra ++ u.keys

def tail (i : Nat) := tailEntry z.e.top z.count i

def head : Block u.code.width :=
  let prefixOps := z.e.pre ++ headOps u.code.width z.e.plan z.first
  if z.branch then
    ⟨z.e.original.params,prefixOps,.branch z.first
      ⟨takeDynamic (dynamicId z.e.top) (suffixId z.e.top),[]⟩
      ⟨initialFallback z.e.top z.count,[]⟩⟩
  else ⟨z.e.original.params,prefixOps ++ z.e.post,z.e.original.term⟩

def inserted : Label → Block u.code.width
  | .dynamic =>
    ⟨[],writes u.code.width z.e.plan none,
      .jump ⟨dynamicEnd (dynamicId z.e.top) (suffixId z.e.top),[]⟩⟩
  | .suffix => ⟨[],z.e.post,z.e.original.term⟩
  | .test i =>
    ⟨[],[],.branch (z.first+(i+1)) ⟨updateId z.e.top i,[]⟩
      ⟨nextFallback z.e.top z.count i,[]⟩⟩
  | .write i =>
    let k := z.e.plan.partition.peeled[i]?.getD 0
    ⟨[],writes u.code.width z.e.plan (some k),
      .jump ⟨staticEnd (dynamicId z.e.top) (suffixId z.e.top),[]⟩⟩

def old (i : Nat) (b : Block u.code.width) := if i = z.e.pc then z.head else b

def code : ExecutionUnit := { u.code with
  blocks := fun i =>
    if i ∈ z.extra then some (z.inserted (decode z.e.top i))
    else (u.code.blocks i).map (z.old i) }

theorem extra_iff : i ∈ z.extra ↔ z.branch ∧
    ∃ l, fits z.count l ∧ number z.e.top l = i := by
  cases h : z.branch <;> simp [extra,h,member]

theorem install (yes : z.branch) (ok : fits z.count label) :
    z.code.blocks (number z.e.top label) = some (z.inserted label) := by
  have present := (z.extra_iff (i := number z.e.top label)).mpr ⟨yes,label,ok,rfl⟩
  simp [code,present,identifies]

theorem installed_old (hb : u.code.blocks i = some b) :
    z.code.blocks i = some (z.old i b) := by
  have small := z.e.maximum i (u.covers _ _ hb)
  have absent : i ∉ z.extra := by
    intro m
    obtain ⟨_,l,_,rfl⟩ := z.extra_iff.mp m
    exact Nat.not_lt.mpr small (ControlFlow.fresh _ l)
  simp [code,absent,hb]

theorem original (hb : u.code.blocks i = some b) : (z.old i b).params = b.params := by
  unfold old
  split
  · rename_i h; subst i
    have eq := Option.some.inj (hb.symm.trans z.e.found)
    subst b
    unfold head; dsimp only; split <;> rfl
  · rfl

theorem cases_block (hb : z.code.blocks i = some b) :
    (∃ a, u.code.blocks i = some a ∧ b = z.old i a) ∨
    z.branch ∧ ∃ l, fits z.count l ∧ i = number z.e.top l ∧ b = z.inserted l := by
  by_cases mem : i ∈ z.extra
  · obtain ⟨yes,l,ok,rfl⟩ := z.extra_iff.mp mem
    exact .inr ⟨yes,l,ok,rfl,Option.some.inj (hb.symm.trans (z.install yes ok))⟩
  · simp only [code,if_neg mem] at hb
    obtain ⟨a,h,rfl⟩ := Option.map_eq_some_iff.mp hb
    exact .inl ⟨a,h,rfl⟩

theorem covers (hb : z.code.blocks i = some b) : i ∈ z.keys := by
  rcases z.cases_block hb with ⟨a,h,_⟩ | ⟨yes,l,ok,rfl,_⟩
  · exact List.mem_append_right _ (u.covers _ _ h)
  · exact List.mem_append_left _ (z.extra_iff.mpr ⟨yes,l,ok,rfl⟩)

end Build
open Build
#print axioms member
#print axioms extra_iff
#print axioms install
#print axioms installed_old
#print axioms original
#print axioms cases_block
#print axioms covers
end Optimizer.Sir.Execution.Scatter.Emit

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

namespace Build
variable (z : Build u)

def emptyAt (pc : Nat) :=
  ∃ b, z.code.blocks pc = some b ∧ b.params = []

def validEdge (edge : Edge) :=
  ∃ b, z.code.blocks edge.target = some b ∧ b.params.map z.code.width = edge.args.map z.code.width

theorem fresh_target (yes : z.branch) {l : Label} (ok : fits z.count l) :
    z.emptyAt (number z.e.top l) := by
  refine ⟨_,z.install yes ok,?_⟩
  cases l <;> rfl

theorem fallback (yes : z.branch) (i : Nat) : z.emptyAt (z.tail i) := by
  unfold tail tailEntry
  split
  · exact z.fresh_target yes (by assumption)
  · exact z.fresh_target yes trivial

theorem valid_jump {pc : Nat} (h : z.emptyAt pc) : z.validEdge ⟨pc,[]⟩ := by
  obtain ⟨b,hit,eq⟩ := h
  exact ⟨b,hit,by simp [eq]⟩

theorem old_edge (hb : u.code.blocks i = some b) {e : Edge} (mem : e ∈ successors b.term) :
    z.validEdge e := by
  obtain ⟨dst,h,eq⟩ := FiniteUnit.target_block hb mem
  exact ⟨_,z.installed_old h,by rw [z.original h]; exact eq⟩

theorem valid_edges (hb : z.code.blocks i = some b) (e : Edge) (he : e ∈ successors b.term) :
    z.validEdge e := by
  rcases z.cases_block hb with ⟨a,h,rfl⟩ | ⟨yes,l,ok,_,rfl⟩
  · unfold old at he
    split at he
    · cases branchEq : z.branch with
      | false =>
        simp only [head,branchEq,Bool.false_eq_true,↓reduceIte] at he
        exact z.old_edge z.e.found he
      | true =>
        simp only [head,branchEq,↓reduceIte,successors,List.mem_cons,List.not_mem_nil,or_false] at he
        rcases he with rfl | rfl
        · exact z.valid_jump (z.fresh_target branchEq (l := .dynamic) trivial)
        · rw [initial_eq]
          exact z.valid_jump (z.fallback branchEq 0)
    · exact z.old_edge h he
  · cases l with
    | suffix => exact z.old_edge z.e.found he
    | dynamic | write =>
      obtain rfl := List.mem_singleton.mp he
      exact z.valid_jump (z.fresh_target yes (l := .suffix) trivial)
    | test j =>
      simp only [inserted,successors,List.mem_cons,List.not_mem_nil,or_false] at he
      rcases he with rfl | rfl
      · exact z.valid_jump (z.fresh_target yes (l := .write j) ok)
      · rw [next_eq]
        exact z.valid_jump (z.fallback yes (j+1))

def unit : FiniteUnit where
  code := z.code
  keys := z.keys
  covers := fun _ _ => z.covers
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨a,ha⟩ := u.entry_block
      exact ⟨_,z.installed_old ha⟩
    exact fun _ _ hb => z.valid_edges hb

theorem entry_signature : signature z.code = signature u.code := by
  obtain ⟨a,ha⟩ := u.entry_block
  have entry : z.code.entry = u.code.entry := rfl
  simp only [signature,entry,z.installed_old ha,ha,Option.map_some]
  exact z.original ha

theorem jump {pc : Nat} (target : z.emptyAt pc) :
    finish z.code (.jump ⟨pc,[]⟩) t = .go pc t := by
  obtain ⟨b,h,eq⟩ := target
  simp only [finish,choose,h,Option.bind_some,eq]
  rfl

theorem choose_target (r a b : Nat) (x : Bool)
    (value : (t.regs r).payload = 0 ↔ x = false) (left : z.emptyAt a) (right : z.emptyAt b) :
    finish z.code (.branch r ⟨a,[]⟩ ⟨b,[]⟩) t = .go (if x then a else b) t := by
  have selected : choose (.branch r ⟨a,[]⟩ ⟨b,[]⟩) t = .inl ⟨if x then a else b,[]⟩ := by
    cases x
    · simp only [choose,if_pos (value.mpr rfl)]; rfl
    · simp only [choose,if_neg (mt value.mp (by decide))]; rfl
  have target : z.emptyAt (if x then a else b) := by split <;> assumption
  simpa only [finish,code,selected,show ∀ e, choose (.jump e) t = Sum.inl e from fun _ => rfl] using z.jump (t := t) target

end Build
open Build
#print axioms fresh_target
#print axioms fallback
#print axioms valid_jump
#print axioms old_edge
#print axioms valid_edges
#print axioms entry_signature
#print axioms jump
#print axioms choose_target
end Optimizer.Sir.Execution.Scatter.Emit

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

namespace Build
variable (z : Build u)

def needs : Label → Frame u.code.width → Frame u.code.width → Prop
  | .test _ => decided z.e.plan z.first
  | _ => fun _ _ => True

inductive Link (z : Build u) : Nat → Frame u.code.width → Nat → Frame u.code.width → Prop where
  | old {i : Nat} {s t : Frame u.code.width} {b : Block u.code.width} (present : u.code.blocks i = some b) (state : Same z.first s t) :
      Link z i s i t
  | added {l : Label} {s t : Frame u.code.width} (yes : z.branch) (ok : fits z.count l)
      (state : Same z.first s t) (data : z.needs l s t) :
      Link z (number z.e.top l) s (number z.e.top l) t

def Agrees (x y : Output u.code.width) := x.1 = y.1 ∧ ControlRel z.Link x.2 y.2

theorem linked_tail (yes : z.branch) (same : Same z.first s t)
    (flags : decided z.e.plan z.first s t) (i : Nat) :
    z.Link (z.tail i) s (z.tail i) t := by
  unfold tail tailEntry
  split
  · exact .added yes (by assumption) same flags
  · exact .added yes trivial same trivial

theorem linked_first (yes : z.branch) (same : Same z.first s t)
    (flags : decided z.e.plan z.first s t) (taken : Bool) :
    z.Link (z.e.chain.start taken) s (z.e.chain.start taken) t := by
  unfold Chain.start
  split
  · exact .added (l := .dynamic) yes trivial same trivial
  · rw [initial_eq]
    exact z.linked_tail yes same flags 0

theorem linked_next (yes : z.branch) (same : Same z.first s t)
    (flags : decided z.e.plan z.first s t) (i : Nat) (ok : i < z.count) (taken : Bool) :
    let target := if taken then updateId z.e.top i else nextFallback z.e.top z.count i
    z.Link target s target t := by
  dsimp only
  split
  · exact .added (l := .write i) yes ok same trivial
  · rw [next_eq]
    exact z.linked_tail yes same flags (i+1)

theorem small_term (hb : u.code.blocks i = some b) :
    ∀ r ∈ termUses b.term, r < z.first := by
  intro r mem
  apply z.fresh
  refine List.mem_append_right _ ?_
  exact FiniteUnit.rows_subset hb _ (List.mem_append_left _ mem)

theorem small_inputs (hb : u.code.blocks i = some b)
    (j : Instruction u.code.width) (m : j ∈ b.instructions) :
    ∀ r ∈ required j, r < z.first := by
  intro r mem
  apply z.fresh
  refine List.mem_append_right _ ?_
  apply FiniteUnit.rows_subset hb
  exact List.mem_append_right _ (List.mem_flatMap.mpr ⟨j,m,mem⟩)

theorem original_finish (hb : u.code.blocks i = some b) (same : Same z.first s t) :
    ControlRel z.Link (finish u.code b.term s) (finish z.code b.term t) := by
  simp only [finish,code,same.chosen (z.small_term hb)]
  cases pick : choose b.term s with
  | inr => exact .exit _ same.world
  | inl e =>
    have edge := choose_mem pick
    obtain ⟨target,ht,_⟩ := FiniteUnit.target_block hb edge
    have args := fun r m => z.small_term hb r
      (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,edge,m⟩))
    have both := same.edge_ok (ps := target.params) args same
    have current := z.installed_old ht
    simp only [code] at current
    dsimp only
    rw [current,ht]
    simp only [Option.bind_some,z.original ht]
    generalize transfer s target.params e.args s = a, transfer t target.params e.args t = b' at both ⊢
    cases both with
    | none => exact .exit _ same.world
    | some link => exact .go (.old ht link)

end Build
open Build
#print axioms linked_tail
#print axioms linked_first
#print axioms linked_next
#print axioms small_term
#print axioms small_inputs
#print axioms original_finish
end Optimizer.Sir.Execution.Scatter.Emit

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

namespace Build
variable (z : Build u)

theorem chunk (read : Copies.Explicit u) (hb : u.code.blocks i = some b)
    {xs : List (Instruction u.code.width)} (part : xs ⊆ b.instructions) (link : Same z.first s t) :
    ResultLink (fun r => r < z.first)
      (body false u.code.signed xs s) (body false u.code.signed xs t) := by
  induction xs generalizing s t with
  | nil => exact ⟨rfl,rfl,link⟩
  | cons j xs ih =>
    have m := part List.mem_cons_self
    have explicit := read j (FiniteUnit.rows_subset hb (fun _ x => x.instructions) m)
    obtain ⟨events,stop,after⟩ := link.step (z.small_inputs hb j m) explicit false u.code.signed
    have same := after.sub (b := fun r => r < z.first) (fun _ h => .inl h)
    rw [body,body]
    generalize execute false u.code.signed j s = a, execute false u.code.signed j t = c at *
    obtain ⟨es,l,status⟩ := a
    obtain ⟨fs,r,exit⟩ := c
    simp only at events stop same
    subst fs exit
    cases status with
    | some => exact ⟨rfl,rfl,same⟩
    | none =>
      obtain ⟨trace,halt,next⟩ := ih (fun _ h => part (List.mem_cons_of_mem _ h)) same
      exact ⟨congrArg (es ++ ·) trace,halt,next⟩

def eval (xs : List (Instruction u.code.width)) (k : Terminator) (s : Frame u.code.width) :
    Output u.code.width :=
  let (es,y,status) := body false u.code.signed xs s
  (es,match status with
      | some err => .exit err y.world
      | none => finish z.code k y)

theorem emitted_step (hit : z.code.blocks i = some b) (t : Frame u.code.width) :
    (lower false z.code).runBlock i t = z.eval b.instructions b.term t := by
  simp only [lower,hit,eval]
  rfl

theorem original_code (read : Copies.Explicit u) (hb : u.code.blocks i = some b)
    {xs : List (Instruction u.code.width)} (part : xs ⊆ b.instructions) (link : Same z.first s t) :
    z.Agrees (Point.eval u false xs b.term s) (z.eval xs b.term t) := by
  obtain ⟨es,err,post⟩ := z.chunk read hb part link
  refine ⟨es,?_⟩
  simp only [Point.eval,eval,err]
  cases (body false u.code.signed xs t).2.2 with
  | some => exact .exit _ post.world
  | none => exact z.original_finish hb post

theorem suffix (read : Copies.Explicit u) (link : Same z.first s t) :
    z.Agrees (z.e.finishHere s) (z.eval z.e.post z.e.original.term t) :=
  z.original_code read z.e.found (List.drop_subset _ _) link

theorem before_site (read : Copies.Explicit u) (link : Same z.first s t) :
    ResultLink (fun r => r < z.first)
      (body false u.code.signed z.e.pre s) (body false u.code.signed z.e.pre t) :=
  z.chunk read z.e.found (List.take_subset _ _) link

end Build
open Build
#print axioms chunk
#print axioms emitted_step
#print axioms original_code
#print axioms suffix
#print axioms before_site
end Optimizer.Sir.Execution.Scatter.Emit

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

namespace Build
variable (z : Build u)

/-- Interpret the unconditional and conditional edits at the original
    program counter, including an early exit from the untouched prefix. -/
theorem run_head (read : Copies.Explicit u) (link : Same z.first s t) :
    z.Agrees (z.e.head s) (z.eval z.head.instructions z.head.term t) := by
  have h := z.before_site read link
  obtain ⟨es,y,halt,l⟩ : ∃ es y halt, body false u.code.signed z.e.pre s = (es,y,halt) := ⟨_,_,_,rfl⟩
  obtain ⟨fs,v,stop,r⟩ : ∃ fs v stop, body false u.code.signed z.e.pre t = (fs,v,stop) := ⟨_,_,_,rfl⟩
  rw [l,r] at h
  obtain ⟨events,status,same⟩ := h
  simp only at events status same
  subst fs stop
  cases halt with
  | some err =>
    cases branchEq : z.branch <;>
      simp only [Agrees,Replace.Edit.head,l,head,branchEq,Bool.false_eq_true,↓reduceIte,eval,body_append,r] <;>
      exact ⟨trivial,.exit _ same.world⟩
  | none =>
    cases branchEq : z.branch with
    | false =>
      obtain ⟨a,run,after⟩ := straight (sg := u.code.signed) z.temps branchEq same
      have plain : conditional z.e.plan u.code.width = false := branchEq
      have follow := z.suffix read after
      simp only [Agrees,Replace.Edit.head,l,head,branchEq,plain,Bool.false_eq_true,↓reduceIte,
        eval,body_append,r,run,List.append_nil]
      exact ⟨congrArg (es ++ ·) follow.1,follow.2⟩
    | true =>
      obtain ⟨a,run,after,selection,flag⟩ := branched (sg := u.code.signed) z.temps branchEq same
      have cond : conditional z.e.plan u.code.width = true := branchEq
      have right : z.emptyAt (initialFallback z.e.top z.count) := by
        rw [initial_eq]; exact z.fallback branchEq 0
      have jump := z.choose_target z.first (takeDynamic (dynamicId z.e.top) (suffixId z.e.top))
        _ _ flag (z.fresh_target branchEq (l := .dynamic) trivial) right
      simp only [Agrees,Replace.Edit.head,l,head,branchEq,cond,↓reduceIte,eval,body_append,r,run,
        List.append_nil,jump]
      exact ⟨trivial,.go (z.linked_first branchEq after selection _)⟩

theorem run_old (read : Copies.Explicit u) (present : u.code.blocks i = some b)
    (link : Same z.first s t) :
    z.Agrees (z.e.compiled.runBlock i s) ((lower false z.code).runBlock i t) := by
  rw [z.emitted_step (z.installed_old present)]
  by_cases here : i = z.e.pc
  · subst i
    have step : z.e.compiled.runBlock z.e.pc s = z.e.head s := by simp [Replace.Edit.compiled]
    rw [step,old,if_pos rfl]
    exact z.run_head read link
  · rw [z.e.outside present here s,Point.runs present,old,if_neg here]
    exact z.original_code read present (List.Subset.refl _) link

end Build
open Build
#print axioms run_head
#print axioms run_old
end Optimizer.Sir.Execution.Scatter.Emit

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

namespace Build
variable (z : Build u)

theorem run_new (read : Copies.Explicit u) (yes : z.branch) (ok : fits z.count label)
    (link : Same z.first s t) (data : z.needs label s t) :
    z.Agrees (z.e.compiled.runBlock (number z.e.top label) s)
      ((lower false z.code).runBlock (number z.e.top label) t) := by
  have site : z.e.compiled.runBlock (number z.e.top label) s = z.e.chain.run label s :=
    z.e.installed yes label ok s
  rw [z.emitted_step (z.install yes ok),site]
  have endAt := z.fresh_target yes (l := .suffix) trivial
  cases label with
  | suffix => exact z.suffix read link
  | dynamic =>
    have jump := z.jump (t := edit z.e.plan t (offset z.e.plan t none)) endAt
    simp only [Chain.run,inserted,eval,write_body,dynamicEnd]
    change z.Agrees _ ([],finish z.code (.jump ⟨number z.e.top .suffix,[]⟩) _)
    rw [jump]
    exact ⟨rfl,.go (.added (l := .suffix) yes trivial (z.temps.same_write link none) trivial)⟩
  | write j =>
    have size : j < z.e.plan.partition.peeled.length := ok
    have atKey := List.getElem?_eq_getElem size
    have hit : z.e.chain.keys[j]? = some z.e.plan.partition.peeled[j] := atKey
    have jump := z.jump (t := edit z.e.plan t (offset z.e.plan t
      (some z.e.plan.partition.peeled[j]))) endAt
    simp only [Chain.run,hit,inserted,atKey,Option.getD_some,eval,write_body,staticEnd]
    change z.Agrees _ ([],finish z.code (.jump ⟨number z.e.top .suffix,[]⟩) _)
    rw [jump]
    exact ⟨rfl,.go (.added (l := .suffix) yes trivial (z.temps.same_write link
      (some z.e.plan.partition.peeled[j])) trivial)⟩
  | test j =>
    have size : j < z.e.plan.partition.peeled.length := ok
    have hit : z.e.chain.keys[j]? = some z.e.plan.partition.peeled[j] := List.getElem?_eq_getElem size
    have flags : decided z.e.plan z.first s t := data
    have right : z.emptyAt (nextFallback z.e.top z.count j) := by
      rw [next_eq]; exact z.fallback yes (j+1)
    have jump := z.choose_target _ (updateId z.e.top j) _ _ (flags j _ (List.getElem?_eq_getElem size))
      (z.fresh_target yes (l := .write j) ok) right
    simp only [Chain.run,hit,inserted,eval,body,jump]
    exact ⟨rfl,.go (z.linked_next yes link flags j size _)⟩

theorem materializes (read : Copies.Explicit u) : Related z.e.compiled (lower false z.code) := by
  refine ⟨z.Link,z.entry_signature.symm,?_,?_⟩
  · rintro m _ rfl seed
    obtain ⟨a,ha⟩ := u.entry_block
    exact .old ha (FrameLink.refl _ _)
  · intro i s j t link
    cases link with
    | old h same => exact z.run_old read h same
    | added yes ok same flags => exact z.run_new read yes ok same flags

theorem preserves_execution (valid : Valid u) (read : Copies.Explicit u) :
    Packed (lower false z.unit.code) (lower false u.code) :=
  (Prune.backwards (z.materializes read)).packed.trans (z.e.packs valid read)

end Build
open Build
#print axioms run_new
#print axioms materializes
#print axioms preserves_execution
end Optimizer.Sir.Execution.Scatter.Emit

namespace Optimizer.Sir.Execution.Scatter.Emit
open SSA Dce Recognize ControlFlow Materialize
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} {i j : Nat} {s t : Frame u.code.width}
  {b : Block u.code.width} {label : Label}

namespace Build
variable (z : Build u)

theorem explicit (read : Copies.Explicit u) : Copies.Explicit z.unit := by
  have original : ∀ pc b, u.code.blocks pc = some b →
      ∀ i ∈ b.instructions, (info i).readsAll = false :=
    fun _ _ hb _ mem => read _ (FiniteUnit.rows_subset hb (fun _ t => t.instructions) mem)
  intro op m
  change Instruction u.code.width at op
  obtain ⟨pc,_,mem⟩ := List.mem_flatMap.mp m
  change op ∈ ((z.code.blocks pc).map Block.instructions).getD [] at mem
  cases hb : z.code.blocks pc with
  | none => simp [hb] at mem; contradiction
  | some b =>
    rw [hb] at mem
    change op ∈ b.instructions at mem
    have old := original _ _ z.e.found op
    have post : op ∈ z.e.post → (info op).readsAll = false :=
      fun h => old (List.drop_subset _ _ h)
    have generated : op ∈ z.e.pre ++ headOps u.code.width z.e.plan z.first →
        (info op).readsAll = false :=
      fun h => (List.mem_append.mp h).elim (fun v => old (List.take_subset _ _ v))
        ((header_uses _ _ _).1.explicit op)
    rcases z.cases_block hb with ⟨a,ha,rfl⟩ | ⟨_,l,_,_,rfl⟩
    · unfold Build.old at mem
      split at mem
      · unfold head at mem
        dsimp only at mem
        split at mem
        · exact generated mem
        · exact (List.mem_append.mp mem).elim generated post
      · exact original _ _ ha _ mem
    · cases l with
      | suffix => exact post mem
      | dynamic => exact (write_uses _ _ none).1.explicit _ mem
      | write j => exact (write_uses _ _ (some (z.e.plan.partition.peeled[j]?.getD 0))).1.explicit _ mem
      | test j => contradiction

/-- One replacement in a normal SIR graph. The result of the pass can
    be used as the input of subsequent instruction and CFG passes. -/
theorem emitted_all_inputs {α : Type} (roots : Roots α) (units : α → FiniteUnit)
    (emitted : ∀ k, Build (units k)) (valid : ∀ k, Valid (units k))
    (read : ∀ k, Copies.Explicit (units k)) (view : Memory → View) :
    Equivalent false view (roots.map fun k => (units k).code)
      (roots.map fun k => (emitted k).unit.code) := by
  intro m requests
  symm
  exact equivalent_aligned (R := Eq) roots _ _ false
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    (fun a => ((emitted a).preserves_execution (valid a) (read a)).aligned) m requests

end Build
open Build
#print axioms explicit
#print axioms emitted_all_inputs
end Optimizer.Sir.Execution.Scatter.Emit
