import Program

namespace Optimizer.Sir

/-- The independent planes of SIRValue. Zero masks include two-state inputs.
    A set mask with zero payload denotes Z and with one payload denotes X. -/
structure Word (w : Nat) where
  payload : BitVec w
  mask : BitVec w
  deriving DecidableEq

/-- eval_mux tests known ones across the entire condition word. When no
    known one exists and some bit is unknown, only disagreements become X. -/
def mux {c w : Nat} (cond : Word c) (yes no : Word w) : Word w :=
  if cond.payload &&& ~~~cond.mask ≠ 0 then yes
  else if cond.mask = 0 then no
  else
    let diff := (yes.payload ^^^ no.payload) ||| (yes.mask ^^^ no.mask)
    ⟨yes.payload ||| diff, yes.mask ||| diff⟩

theorem mux_same {c w : Nat} (cond : Word c) (x : Word w) :
    mux cond x x = x := by
  simp [mux]

/-- UnaryOp::Ident sign extends only when widening into a narrow register. -/
def castWord {w : Nat} (dst : Nat) (signed : Bool) (x : Word w) : Word dst :=
  if signed && w < dst && dst ≤ 64 then
    ⟨x.payload.signExtend dst, x.mask.signExtend dst⟩
  else
    ⟨x.payload.setWidth dst, x.mask.setWidth dst⟩

variable {width : Nat → Nat} {PC World Other Event : Type}

/-- The verifier checks TYPE.MUX_THEN_WIDTH and TYPE.MUX_ELSE_WIDTH.
    The condition width and all signedness declarations are independent. -/
inductive Op (width : Nat → Nat) (Other : Type) where
  | mux (dst cond yes no : Nat)
      (hy : width yes = width dst) (hn : width no = width dst)
  | ident (dst src : Nat)
  | other (op : Other)

/-- Equal-arm case in apply_sccp_rewrites, before any dead code cleanup. -/
def foldMux : Op width Other → Op width Other
  | .mux dst cond yes no hy hn =>
      if yes = no then .ident dst yes else .mux dst cond yes no hy hn
  | op => op

structure State (width : Nat → Nat) (PC World : Type) where
  pc : PC
  regs : (r : Nat) → Word (width r)
  world : World

def write (next : PC → PC) (s : State width PC World)
    (dst : Nat) (value : Word (width dst)) : State width PC World :=
  { s with pc := next s.pc,
           regs := fun r => if h : dst = r then h ▸ value else s.regs r }

variable (signed : Nat → Bool) (next : PC → PC)
    (other : Other → State width PC World → Option Event × State width PC World)

/-- All other instructions, including branches and observable effects, share
    an arbitrary transition. Register reads are total for well-formed uses. -/
def step (op : Op width Other) (s : State width PC World) :
    Option Event × State width PC World :=
  match op with
  | .mux dst cond yes no hy hn =>
      let x : Word (width dst) := hy ▸ s.regs yes
      let y : Word (width dst) := hn ▸ s.regs no
      (none, write next s dst (mux (s.regs cond) x y))
  | .ident dst src =>
      (none, write next s dst (castWord (width dst) (signed src) (s.regs src)))
  | .other op => other op s

private theorem cast_same {w d : Nat} (h : w = d) (sign : Bool) (x : Word w) :
    castWord d sign x = (h ▸ x : Word d) := by
  subst d
  simp [castWord]

theorem foldMux_step (i : Op width Other) (s : State width PC World) :
    step signed next other (foldMux i) s = step signed next other i s := by
  cases i with
  | mux dst cond yes no hy hn =>
    by_cases same : yes = no
    · subst no
      simp only [foldMux, ↓reduceIte, step, mux_same, cast_same hy]
    · simp [foldMux, same]
  | ident | other => rfl

/-- For any program, any choice of rewritten sites and every initial state,
    all finite execution prefixes have identical events and final states. -/
theorem foldMux_sound (p : Program PC (Op width Other)) (selected : PC → Bool) :
    run (step signed next other) State.pc
      (fun pc => if selected pc then foldMux (p pc) else p pc) =
    run (step signed next other) State.pc p :=
  sites_sound _ _ foldMux (foldMux_step signed next other) p selected

/-- Dropping the equal-arm guard would replace the X result by Z here. -/
example : mux (c := 1) (w := 1) ⟨1, 1⟩ ⟨0, 1⟩ ⟨0, 0⟩ ≠ ⟨0, 1⟩ := by decide

#print axioms foldMux_sound

end Optimizer.Sir
