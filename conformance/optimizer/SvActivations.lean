import SirBuilder
import SvNBAInput

namespace Optimizer.SV.NBA.Driver
open Sir.Execution
open Sir.Trace (Observation Path)
variable {w n : Nat}

/-- A time slot has one ordered, delay-free batch. Its source
    transition is independent of the SIR machine. The driver dispatches
    arbitrarily many such slots, without an event queue inside a slot. -/
structure Batch (w : Nat) where
  advance : State w → State w
  body : FiniteUnit
  valid : SSA.Valid body
  closed : signature body.code = []
  correct : ∀ m, ∃ m',
    (lower true body.code).runBlock body.code.entry (initial body.code.width m) =
      ([],.exit .returned m') ∧ view w m' = advance (view w m)

def assignments (w : Nat) (code : List Assignment) : Batch w where
  advance s := slot s code
  body := finite w code
  valid := valid_ssa w code
  closed := rfl
  correct m := by
    obtain ⟨t,exec,result⟩ := slot_sound code (initial (fun _ => w) m)
    refine ⟨t.world,?_,result⟩
    unfold run at exec
    simp only [finite,unit,lower,↓reduceIte,exec,finish,choose]

abbrev Circuit (w n : Nat) := Fin n → Batch w

def context (n : Nat) (exposed : List Nat) : Optimization.Context (Fin n) where
  ids := List.finRange n
  complete := by simp
  roots := ⟨[], fun event entry => match entry with
    | .transition => if h : event < n then some [⟨event,h⟩] else none
    | _ => none⟩
  comb := fun _ => false
  exposed := exposed

def source (c : Circuit w n) : Optimization.Program (Fin n) :=
  ⟨fun i => (c i).body, fun i => (c i).valid⟩

structure Activation (w n : Nat) where
  target : Fin n
  writes : List (Update w)

def patches (xs : List (Update w)) : List Patch :=
  xs.map fun v => ⟨v.1,0,w,encode v.2⟩

def Activation.input (a : Activation w n) : Input :=
  ⟨patches a.writes,.update a.target.val .transition,[]⟩

theorem store_word (m : Memory) (dst : Nat) (x : Vec w) :
    view w (store m dst 0 w (unpack (encode x))) = put (view w m) dst x := by
  funext a
  by_cases same : a = dst
  · subst a; simp [view, put, load_store,decode_encode]
  · simp [view, put, load, store, same]

theorem drive (a : Activation w n) (m : Memory) :
    view w (a.input.drive m) = publish a.writes (view w m) := by
  obtain ⟨event,xs⟩ := a
  induction xs generalizing m with
  | nil => rfl
  | cons v xs ih =>
    rw [publish,← store_word]
    exact ih _

#print axioms assignments
#print axioms store_word
#print axioms drive
end Optimizer.SV.NBA.Driver

namespace Optimizer.SV.NBA.Driver
open Sir.Execution
open Sir.Trace (Observation Path)
variable {w n : Nat}

abbrev Snapshot (w : Nat) := List (Vec w)
abbrev History (w : Nat) := List (Event (Snapshot w)) × Status × Snapshot w

def advance (c : Circuit w n) (a : Activation w n) (s : State w) :=
  (c a.target).advance (publish a.writes s)

/-- Reference observations use source values throughout. Each input
    drives whole variables before the selected batch samples its RHSs. -/
def history (c : Circuit w n) (visible : List Nat) :
    State w → List (Activation w n) → History w
  | s,[] => ([],.returned,visible.map s)
  | s,a::rest =>
    let t := advance c a s
    let after := history c visible t rest
    (.completed a.input.request (visible.map t) :: after.1,after.2)

def original (c : Circuit w n) (visible : List Nat) :=
  let host := context n visible
  machine (host.view (readout w)) ((host.program (source c).units).map (lower true))

theorem start (c : Circuit w n) (visible : List Nat) (m : Memory) (a : Activation w n)
    (rest : List Input) :
    original c visible (.ready m (a.input :: rest)) =
      .more [] (.pending (a.input.drive m) [lower true (c a.target).body.code] a.input rest) := by
  simp only [original,machine,Optimization.Context.program,select,Roots.map,Activation.input,
    context,dif_pos a.target.isLt,Option.map_some,List.map_cons,List.map_nil,source]

theorem activate (c : Circuit w n) (visible : List Nat) (m : Memory) (a : Activation w n)
    (rest : List Input) :
    ∃ t, view w t = advance c a (view w m) ∧
      Path (original c visible) (.ready m (a.input :: rest))
        [.completed a.input.request (visible.map (view w t))] (.ready t rest) := by
  let batch := c a.target
  let t := a.input.drive m
  let u := lower true batch.body.code
  obtain ⟨v,eval,final⟩ := batch.correct t
  have next : original c visible (.pending t [u] a.input rest) =
      .more [] (.active u u.entry (initial u.width t) [] a.input rest) := by
    have empty : u.params = [] := batch.closed
    simp only [original,machine,Activation.input,empty,List.headD_nil,
      List.length_nil,↓reduceIte,bindArguments,List.zip_nil_left,List.foldl_nil,List.tail_nil]
    rfl
  have step : original c visible (.active u u.entry (initial u.width t) [] a.input rest) =
      .more [] (.pending v [] a.input rest) := by
    change u.runBlock u.entry (initial u.width t) = ([],.exit .returned v) at eval
    simp only [original,machine,eval,List.map_nil]
  have done : original c visible (.pending v [] a.input rest) =
      .more [.completed a.input.request (visible.map (view w v))] (.ready v rest) := by
    simp only [original,machine,Optimization.Context.view,readout,context,List.map_map,Function.comp_def]
    rfl
  refine ⟨v,?_,?_⟩
  · rw [final]; unfold t; rw [drive]; rfl
  · exact Path.cons (start c visible m a rest) (.cons next (.cons step (.cons done (.refl _))))

theorem complete (c : Circuit w n) (visible : List Nat) (m : Memory) (xs : List (Activation w n)) :
    let result := history c visible (view w m) xs
    Sir.Trace.observe (original c visible) (.ready m (xs.map Activation.input))
      (.finished result.1 result.2) := by
  induction xs generalizing m with
  | nil =>
    refine ⟨_,.refl _,?_⟩
    simp only [original,machine,history,Optimization.Context.view,readout,context,List.map_map,Function.comp_def]
    rfl
  | cons a rest ih =>
    obtain ⟨t,update,path⟩ := activate c visible m a (rest.map Activation.input)
    obtain ⟨u,after,stop⟩ := ih t
    simp only [history,← update,List.map_cons]
    exact ⟨u,path.append after,stop⟩

#print axioms start
#print axioms activate
#print axioms complete
end Optimizer.SV.NBA.Driver

namespace Optimizer.SV.NBA.Driver
open Sir.Execution
open Sir.Trace (Observation Path)
variable {w n : Nat}

section
open Sir.Trace
variable {S E R : Type} {step : Machine S E R} {s : S} {es fs : List E} {v : R}

theorem before_stop (done : Sir.Trace.observe step s (.finished es v))
    {t} (seen : Path step s fs t) :
    ∃ tail, es = fs ++ tail := by
  obtain ⟨u,complete,stop⟩ := done
  induction seen generalizing es with
  | refl => exact ⟨_,rfl⟩
  | cons head _ ih =>
    cases complete with
    | refl => rw [head] at stop; contradiction
    | cons same rest =>
      rw [head] at same; cases same
      obtain ⟨tail,rfl⟩ := ih rest
      exact ⟨tail,List.append_assoc .. |>.symm⟩

def resultOf (es : List E) (v : R) : Observation E R → Prop
  | .seen fs => ∃ tail, es = fs ++ tail
  | .finished fs u => es = fs ∧ v = u

theorem exact_trace (done : Sir.Trace.observe step s (.finished es v)) :
    Sir.Trace.observe step s = resultOf es v := by
  funext o; apply propext
  cases o with
  | finished fs u =>
    constructor
    · exact fun h => finished_unique done h
    · rintro ⟨rfl,rfl⟩; exact done
  | seen fs =>
    constructor
    · rintro ⟨more,t,p⟩
      obtain ⟨tail,eq⟩ := before_stop done p
      exact ⟨more ++ tail,by rw [eq,List.append_assoc]⟩
    · rintro ⟨more,eq⟩
      obtain ⟨t,p,_⟩ := done
      exact ⟨more,t,eq ▸ p⟩
end

abbrev Schedule (n : Nat) := List (Builder.Invocation (Fin n) true)

def optimized (c : Circuit w n) (visible : List Nat) (calls : Schedule n) :=
  let host := context n visible
  host.program (Builder.pipeline host calls (source c)).units

theorem all_inputs (c : Circuit w n) (visible : List Nat) (calls : Schedule n)
    (s : State w) (xs : List (Activation w n)) :
    let result := history c visible s xs
    Sir.Execution.observe true ((context n visible).view (readout w)) (optimized c visible calls)
        (memory s) (xs.map Activation.input) =
      resultOf result.1 result.2 := by
  have eq := (Builder.arbitrary (context n visible) calls (source c)).2 (readout w)
  unfold optimized
  rw [← eq (memory s) (xs.map Activation.input)]
  have full := complete c visible (memory s) xs
  rw [view_memory] at full
  exact exact_trace full

/-- No semantic precondition on the source assignments, the four-state
    inputs, the event order or the optimizer options. The source slots
    themselves must be ordered, delay-free batches of static variables. -/
theorem source_to_builder (bodies : Fin n → List Assignment) (visible : List Nat)
    (calls : Schedule n) (s : State w) (xs : List (Activation w n)) :
    let c := fun i => assignments w (bodies i)
    let result := history c visible s xs
    Sir.Execution.observe true ((context n visible).view (readout w)) (optimized c visible calls)
        (memory s) (xs.map Activation.input) =
      resultOf result.1 result.2 :=
  all_inputs _ _ _ _ _

#print axioms before_stop
#print axioms exact_trace
#print axioms all_inputs
#print axioms source_to_builder
end Optimizer.SV.NBA.Driver
