import SirSSACheck
import SvIntegralEmit

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open Sir.Execution.SSA Sir.Execution.Dce
variable {env : SSA.Set} {s : Regs w}

abbrev Statement (w : Nat) := Nat × Expr w
abbrev Pending := List (Nat × Nat)

def sample (s : State w) (xs : List (Statement w)) : List (Update w) :=
  xs.map fun a => (a.1,a.2.eval s)

def slot (xs : List (Statement w)) (s : State w) := publish (sample s xs) s

def values (regs : Nat → Sir.Word w) (queue : Pending) : List (Update w) :=
  queue.map fun a => (a.1,decode (regs a.2))

structure Plan (w i : Nat) (xs : List (Statement w)) where
  tape : Tape w i
  queue : Pending
  allocated : ∀ p ∈ queue, p.2 < tape.next
  correct : ∀ s, values (tape.eval s).regs queue = sample (view w s.world) xs

/-- A later capture may use earlier state, but never an earlier
    assignment's pending value. All RHSs see the same source memory. -/
def capture (i : Nat) : (xs : List (Statement w)) → Plan w i xs
  | [] => ⟨.empty w i,[],by simp,fun _ => rfl⟩
  | (dst,rhs)::tail =>
    let x := compile i rhs
    let y := capture x.tape.next tail
    { tape := x.tape.append y.tape
      queue := (dst,x.dst) :: y.queue
      allocated := by
        intro p mem
        rcases List.mem_cons.mp mem with rfl | m
        · exact Nat.lt_of_lt_of_le x.bound y.tape.lower
        · exact y.allocated _ m
      correct := by
        intro s
        change (dst,decode ((y.tape.eval (x.tape.eval s)).regs x.dst)) ::
          values (y.tape.eval (x.tape.eval s)).regs y.queue =
          (dst,rhs.eval (view w s.world)) :: sample (view w s.world) tail
        rw [y.tape.keeps _ _ x.bound,x.correct,y.correct,x.tape.world]
    }

def stores (w : Nat) (queue : Pending) : List (Line w) :=
  queue.map fun p => .other (.store p.1 0 w p.2 (Nat.le_refl _))

theorem store_defs (w : Nat) (queue : Pending) : written (lines (stores w queue)) = [] := by
  induction queue with
  | nil => rfl
  | cons _ _ ih =>
    simp only [lines,stores,List.map_cons,Typed.Line.other_inst,written,List.filterMap_cons,info,effect]
    exact ih

theorem stores_defined (queue : Pending) (ok : ∀ p ∈ queue, env p.2) :
    defined .ret (lines (stores w queue)) env := by
  induction queue generalizing env with
  | nil => simp [lines,stores,defined,termUses,Projected.controlUses,successors]
  | cons p queue ih =>
    simp only [lines,stores,List.map_cons,Typed.Line.other_inst]
    constructor
    · intro r h
      have eq : r = p.2 := by cases w <;> simp_all [required,info,effect]
      subst r
      exact ok _ List.mem_cons_self
    · exact ih fun p m => .inl (ok p (List.mem_cons_of_mem _ m))

theorem store_run (queue : Pending) (s : Regs w) :
    ∃ t, run (lines (stores w queue)) s = ([],t,none) ∧
      view w t.world = publish (values s.regs queue) (view w s.world) := by
  induction queue generalizing s with
  | nil => exact ⟨s,rfl,rfl⟩
  | cons p queue ih =>
    let next := {s with world := store s.world p.1 0 w (unpack (s.regs p.2))}
    obtain ⟨t,exec,final⟩ := ih next
    refine ⟨t,?_,?_⟩
    · simp only [lines,stores,List.map_cons,Typed.Line.other_inst,run,body,execute,List.nil_append]
      exact exec
    · have law := Driver.store_word s.world p.1 (decode (s.regs p.2))
      rw [encode_decode] at law
      rw [final]
      change publish (values s.regs queue) (view w (store _ _ _ _ _)) = _
      rw [law]
      rfl

#print axioms capture
#print axioms store_defs
#print axioms stores_defined
#print axioms store_run
end Optimizer.SV.NBA.Integral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open Sir.Execution.SSA Sir.Execution.Dce
variable {env : SSA.Set} {s : Regs w}

def output (xs : List (Statement w)) :=
  let p := capture 0 xs
  p.tape.rows ++ stores w p.queue

def generate (xs : List (Statement w)) : Typed.Source where
  width := widths w
  sign := mode.signed
  bit := mode.bit
  entry := 0
  nodes := fun pc => if pc = 0 then some ⟨[],output xs,.ret⟩ else none
  keys := [0]
  complete := by intro i b h; split at h <;> simp_all
  cfg := by
    refine ⟨⟨_, _,rfl⟩,?_⟩
    intro pc ps k h e m
    simp only [layout] at h
    split at h <;> simp at h
    obtain ⟨rfl,rfl⟩ := h
    contradiction

theorem allocated (xs : List (Statement w)) : (written (lines (output xs))).Nodup := by
  let p := capture 0 xs
  rw [output,lines,List.map_append,written_append]
  change (written (lines p.tape.rows) ++ written (lines (stores w p.queue))).Nodup
  rw [store_defs,List.append_nil]; exact p.tape.unique

theorem declared (xs : List (Statement w)) (a : SSA.Set) : defined .ret (lines (output xs)) a := by
  let p := capture 0 xs
  have prev : ∀ r < 0, a r := by intro r h; omega
  rw [output,lines,List.map_append]
  exact (p.tape.ready a prev).append (stores_defined p.queue
    (fun item m => p.tape.available prev _ (p.allocated item m)))

theorem valid (xs : List (Statement w)) : Valid ((generate xs).unit true) := by
  constructor
  · intro pc h
    obtain rfl : pc = 0 := List.mem_singleton.mp h
    exact ⟨_,.start⟩
  · simpa [sites,FiniteUnit.rows,Typed.Source.unit,generate,Typed.Node.block,lines,mode]
      using allocated xs
  · intro pc b hit
    simp only [Typed.Source.unit,generate] at hit
    split at hit
    · cases hit
      exact declared xs _
    · contradiction

theorem capture_slot (xs : List (Statement w)) (s : Regs w) :
    ∃ t, run (lines (output xs)) s = ([],t,none) ∧ view w t.world = slot xs (view w s.world) := by
  let p := capture 0 xs
  obtain ⟨t,exec,final⟩ := store_run p.queue (p.tape.eval s)
  refine ⟨t,?_,?_⟩
  · rw [output,lines,List.map_append]
    change run (lines p.tape.rows ++ lines (stores w p.queue)) s = _
    have head := p.tape.runs s
    unfold run at head exec ⊢
    simp only [body_append,head,exec,List.nil_append]
  · rw [final,p.correct,p.tape.world]; rfl

def batch (xs : List (Statement w)) : Driver.Batch w where
  advance := slot xs
  body := (generate xs).unit true
  valid := valid xs
  closed := rfl
  correct m := by
    obtain ⟨t,exec,result⟩ := capture_slot xs (initial (widths w) m)
    refine ⟨t.world,?_,result⟩
    unfold run lines mode at exec
    simp only [lower,Typed.Source.unit,generate,Typed.Node.block,mode,↓reduceIte,
      Option.map_some,exec,finish,choose]

/-- The compiler supplies the typed ALU syntax to constant propagation
    and value numbering. No external instruction annotations are needed. -/
def layoutOf (xs : List (Statement w)) : Typed.Layout (batch xs).body true :=
  (generate xs).indexed true

#print axioms allocated
#print axioms declared
#print axioms valid
#print axioms capture_slot
#print axioms batch
#print axioms layoutOf
end Optimizer.SV.NBA.Integral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open Driver
variable {n : Nat}
abbrev Bodies (w n : Nat) := Fin n → List (Statement w)

/-- One source evaluation per external transition, in schedule order.
    No compiler register or machine state occurs in the evaluation. -/
def simulate (bs : Bodies w n) (visible : List Nat) :
    State w → List (Activation w n) → History w
  | s,[] => ([],.returned,visible.map s)
  | s,a::rest =>
    let t := slot (bs a.target) (publish a.writes s)
    let after := simulate bs visible t rest
    (.completed a.input.request (visible.map t) :: after.1,after.2)

def design (bs : Bodies w n) : Circuit w n := fun i => batch (bs i)

theorem outcome (bs : Bodies w n) (visible : List Nat) (s : State w)
    (xs : List (Activation w n)) : history (design bs) visible s xs = simulate bs visible s xs := by
  induction xs generalizing s with
  | nil => rfl
  | cons a xs ih => rw [history,simulate,ih]; rfl

inductive Preparation where
  | none | constants | common

def prepare (bs : Bodies w n) : Preparation → Optimization.Program (Fin n)
  | .none => source (design bs)
  | .constants =>
    ⟨fun i => (generate (bs i)).constants true,
      fun i => (layoutOf (bs i)).sccp.preserves Sccp.fifo (valid (bs i))⟩
  | .common =>
    ⟨fun i => (generate (bs i)).common true (valid (bs i)),
      fun i => (layoutOf (bs i)).preserves (layoutOf (bs i)).sccp.cert.mark (valid (bs i))⟩

theorem equivalent (bs : Bodies w n) (pre : Preparation) (host : Optimization.Context (Fin n)) :
    Equivalent true (host.view (readout w)) (host.program (source (design bs)).units)
      (host.program (prepare bs pre).units) := by
  cases pre with
  | none => exact fun _ _ => rfl
  | constants =>
    exact Typed.Source.constants_all_inputs true _ host.roots (fun i => generate (bs i))
      (fun i => valid (bs i))
  | common =>
    exact Typed.Source.gvn_all_inputs true _ host.roots (fun i => generate (bs i))
      (fun i => valid (bs i))

/-- Every finite sequence of activations agrees with the source. The
    optional first pass operates on the actual typed expressions emitted
    by the compiler, before arbitrary invocations of the SIR builder. -/
theorem source_to_builder (bs : Bodies w n) (visible : List Nat) (pre : Preparation)
    (calls : Schedule n) (s : State w) (xs : List (Activation w n)) :
    let host := context n visible
    let result := simulate bs visible s xs
    let code := Builder.pipeline host calls (prepare bs pre)
    Sir.Execution.observe true (host.view (readout w)) (host.program code.units)
        (memory s) (xs.map Activation.input) =
      resultOf result.1 result.2 := by
  let host := context n visible
  have opt := (Builder.arbitrary host calls (prepare bs pre)).2 (readout w)
  have whole := Driver.all_inputs (design bs) visible [] s xs
  dsimp only at whole ⊢
  rw [← opt (memory s) (xs.map Activation.input),← equivalent bs pre host,← outcome]
  exact whole

#print axioms outcome
#print axioms equivalent
#print axioms source_to_builder
end Optimizer.SV.NBA.Integral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open SSA

private def sum : Expr 4 :=
  .binary (.numeric (.arith .add)) (.literal (fun _ => .one)) (.literal (fun _ => .one))

private def exampleBody : List (Statement 4) := [(0,sum),(1,sum)]

private def definitions (u : FiniteUnit) :=
  ((u.code.blocks 0).map fun b => written b.instructions).getD []

theorem source_defs : definitions ((generate exampleBody).unit true) = [0,1,2,3,4,5] := by
  decide +kernel

theorem wrapped_add :
    (((generate exampleBody).indexed true).sccp.solve Sccp.fifo).values 2 = .constant ⟨14,0⟩ := by
  rw [Sccp.Layout.solve_eq_run]
  decide +kernel

theorem folded_add :
    definitions ((generate exampleBody).constants true) = [2,5] := by
  unfold Typed.Source.constants Sccp.Layout.optimize
  rw [Sccp.Layout.solve_eq_run]
  decide +kernel

/-- One numbering round shares the literals. Both additions were
    keyed before the copies of those literals were propagated. -/
theorem reused_literals :
    definitions ((generate exampleBody).common true (valid exampleBody)) = [0,2,5] := by
  decide +kernel

#print axioms source_defs
#print axioms wrapped_add
#print axioms folded_add
#print axioms reused_literals
end Optimizer.SV.NBA.Integral
