import MirMemory
import MirNarrow

namespace Optimizer.Mir.Memory.Narrow
open MirDce Flow Uses Projected

variable {E : Type} {l r : Program E} {pre post : Code E} {i : Inst E} {inputs : List Reg}

/-- Preserve the global uses and definition order so the initial counts
    are valid at all subsequent cursor positions, even across blocks. -/
def focus (l : Program E) (pre post : Code E) (r : Program E) :=
  source (l ++ (pre ++ post) :: r)

theorem paired (l : Program E) (h : Found E) (x d : Reg) (a : Area) (c : Consumer)
    (post : Code E) (r : Program E) :
    focus l (h.rebuild x a ++ [c.use d x]) post r =
    pair (source l) (ops h.pre) (h.addr.load x a).op (ops h.gap) (c.use d x).op
      (ops post) (source r) := by
  simp [focus, source_eq, pair, Found.rebuild, ops]

def choose (inputs : List Reg) (pre : Code E) (i : Inst E) : Option (Code E) := do
  let u ← user i
  if armUnique (Uses.count .arm64 u.src 0 inputs) u.op.width then
    let h ← search u.src pre.reverse []
    let sz ← u.op.choose h.area
    some (h.rebuild u.src (u.op.shift h.area sz) ++ [u.op.adjust.use u.dst u.src])
  else none

def edit (inputs : List Reg) (pre : Code E) (i : Inst E) : Code E :=
  (choose inputs pre i).getD (pre ++ [i])

theorem chosen {zs : Code E} (eq : choose inputs pre i = some zs) :
    ∃ (u : Site) (h : Found E) (sz : Size),
      inputs.count u.src = 1 ∧ u.op.Fits h.area sz ∧
      pre = h.rebuild u.src h.area ∧ i = u.op.use u.dst u.src ∧
      zs = h.rebuild u.src (u.op.shift h.area sz) ++ [u.op.adjust.use u.dst u.src] := by
  rw [choose] at eq
  cases ueq : user i with
  | none => simp [ueq] at eq
  | some u =>
    simp only [ueq, Option.bind_eq_bind, count_eq, cap, Nat.zero_add, arm_unique, decide_eq_true_eq] at eq
    simp only [Option.bind] at eq
    split at eq
    · rename_i once
      cases heq : search u.src pre.reverse [] with
      | none => simp [heq] at eq
      | some h =>
        cases seq : u.op.choose h.area with
        | none => simp [heq, seq] at eq
        | some sz =>
          refine ⟨u,h,sz,once.1,(Consumer.chosen seq).1,selected heq,user_eq ueq,?_⟩
          simpa [heq,seq] using eq.symm
    · contradiction

theorem changes (uses : used (focus l pre (i :: post) r) = inputs)
    (ok : (definitions (focus l pre (i :: post) r)).Nodup) :
    Preserves (focus l pre (i :: post) r) (focus l (edit inputs pre i) post r) := by
  have orig : focus l pre (i :: post) r = focus l (pre ++ [i]) post r := by simp [focus]
  rw [orig] at uses ok ⊢
  unfold edit
  cases eq : choose inputs pre i with
  | none => exact .refl _
  | some zs =>
    obtain ⟨u,h,sz,one,fit,rfl,rfl,rfl⟩ := chosen eq
    simp only [Option.getD_some, paired] at uses ok ⊢
    rw [← uses] at one
    exact one_pair (u.op.reads_once _ _) (h.addr.dst _ _) one ok (segment _ fit)

#print axioms paired
#print axioms chosen
#print axioms changes
end Optimizer.Mir.Memory.Narrow

namespace Optimizer.Mir.Memory.Narrow
open MirDce Flow

variable {E : Type} {l r p : Program E} {inputs : List Reg} {pre post : Code E}

def scan (inputs : List Reg) (pre : Code E) : Code E → Code E
  | [] => pre
  | i :: xs => scan inputs (edit inputs pre i) xs

theorem block (uses : used (focus l pre post r) = inputs)
    (ok : (definitions (focus l pre post r)).Nodup) :
    Preserves (focus l pre post r) (focus l (scan inputs pre post) [] r) := by
  induction post generalizing pre with
  | nil => exact .refl _
  | cons i xs ih =>
    have now := changes uses ok
    exact now.trans (ih (now.inputs.trans uses) (now.outputs.symm ▸ ok))

theorem blocks (uses : used (source (l ++ r)) = inputs)
    (ok : (definitions (source (l ++ r))).Nodup) :
    Preserves (source (l ++ r)) (source (l ++ r.map (scan inputs []))) := by
  induction r generalizing l with
  | nil => exact .refl _
  | cons xs r ih =>
    have first := block (l := l) (r := r) (pre := []) (post := xs) uses ok
    simp only [focus, List.nil_append, List.append_nil] at first
    let l' := l ++ [scan inputs [] xs]
    have step (rs : Program E) : l' ++ rs = l ++ scan inputs [] xs :: rs := by simp [l']
    have next := ih (l := l') (by rw [step]; exact first.inputs.trans uses)
      (by rw [step,first.outputs]; exact ok)
    rw [step,step] at next
    exact first.trans next

def run (p : Program E) := p.map (scan (used (source p)) [])

theorem preserves (ok : (definitions (source p)).Nodup) : Preserves (source p) (source (run p)) :=
  blocks (l := []) (r := p) rfl ok

theorem all_inputs (ok : (definitions (source p)).Nodup) (pc : World E → Nat) :
    trace pc (source (run p)) = trace pc (source p) :=
  (preserves ok).trace_eq pc

#print axioms block
#print axioms blocks
#print axioms preserves
#print axioms all_inputs
end Optimizer.Mir.Memory.Narrow

namespace Optimizer.Mir.Memory.Overwrite
open MirDce Projected

structure Item where
  area : Area
  index : Nat
  deriving DecidableEq

variable {E : Type}

/-- Which old entries are marked, and which survive this instruction? -/
def covered (old : Area) : Inst E → Bool
  | .store a _ => armCover a.start a.stop old.start old.stop
  | _ => false

def survives (old : Area) (i : Inst E) : Bool :=
  match i with
  | .store .. => !covered old i
  | .load _ a => armRead old.start old.stop a.start a.stop
  | .indexed .. | .peek .. | .barrier .. => false
  | _ => true

def insert (pos : Nat) (i : Inst E) (pending : List Item) : List Item :=
  match i with
  | .store a _ => ⟨a,pos⟩ :: pending
  | _ => pending

def fresh (pos : Nat) (pending : List Item) :=
  pending.filter fun t => armPending pos t.index

def retain (pos : Nat) (i : Inst E) (pending : List Item) :=
  (fresh pos pending).filter fun t => survives t.area i

def killed (pos : Nat) (i : Inst E) (pending : List Item) :=
  ((fresh pos pending).filter (fun t => covered t.area i)).map Item.index

/-- A forward pass, keeping the indices whose bit is set in dead[]. -/
def mark (pos : Nat) (pending : List Item) : Code E → List Nat
  | [] => []
  | i :: xs => killed pos i pending ++
    mark (pos + 1) (insert pos i (retain pos i pending)) xs

/-- Independent specification of the lifetime of one store. -/
def dies (t : Item) (pos : Nat) : Code E → Bool
  | [] => false
  | i :: xs => armPending pos t.index &&
    (covered t.area i || (survives t.area i && dies t (pos+1) xs))

def doomed (pos : Nat) (i : Inst E) (xs : Code E) :=
  match i with
  | .store a _ => dies ⟨a,pos⟩ (pos+1) xs
  | _ => false

def dead (pos : Nat) : Code E → List Nat
  | [] => []
  | i :: xs =>
    let tail := dead (pos+1) xs
    if doomed pos i xs then pos :: tail else tail

def Pending (n pos : Nat) (xs : Code E) (q : List Item) :=
  ∃ t ∈ q, t.index = n ∧ dies t pos xs = true

theorem pushed (n pos : Nat) (i : Inst E) (xs : Code E) (q : List Item) :
    Pending n (pos+1) xs (insert pos i q) ↔
    (pos = n ∧ doomed pos i xs = true) ∨ Pending n (pos+1) xs q := by
  cases i <;> simp [Pending, insert, doomed]

theorem tagged (n pos : Nat) (i : Inst E) (xs : Code E) (q : List Item) :
    Pending n pos (i :: xs) q ↔
    n ∈ killed pos i q ∨ Pending n (pos+1) xs (retain pos i q) := by
  simp only [Pending, dies, killed, retain, fresh, List.mem_map, List.mem_filter,
    Bool.and_eq_true, Bool.or_eq_true]
  constructor
  · rintro ⟨t, mem, rfl, live, hit | next⟩
    · exact .inl ⟨t, ⟨⟨mem,live⟩,hit⟩, rfl⟩
    · exact .inr ⟨t, ⟨⟨mem,live⟩,next.1⟩, rfl, next.2⟩
  · rintro (⟨t,⟨⟨mem,live⟩,hit⟩,rfl⟩ | ⟨t,⟨⟨mem,live⟩,pass⟩,rfl,later⟩)
    · exact ⟨t,mem,rfl,live,.inl hit⟩
    · exact ⟨t,mem,rfl,live,.inr ⟨pass,later⟩⟩

theorem marked (n pos : Nat) (q : List Item) (xs : Code E) :
    n ∈ mark pos q xs ↔ Pending n pos xs q ∨ n ∈ dead pos xs := by
  induction xs generalizing pos q with
  | nil => simp [mark, Pending, dies, dead]
  | cons i xs ih =>
    rw [mark, List.mem_append, ih, pushed, tagged, dead]
    split <;> simp_all only [List.mem_cons] <;> grind

theorem bits (n : Nat) (xs : Code E) :
    n ∈ mark 0 [] xs ↔ n ∈ dead 0 xs := by simp [marked, Pending]

#print axioms tagged
#print axioms marked
#print axioms bits
end Optimizer.Mir.Memory.Overwrite

namespace Optimizer.Mir.Memory.Overwrite
open MirDce Uses Flow

variable {E : Type} {s : Scope} {xs : Code E}

def sweep (dead : List Nat) (pos : Nat) : Code E → Code E
  | [] => []
  | i :: xs =>
    let tail := sweep dead (pos+1) xs
    if dead.contains pos then tail else i :: tail

def eliminate (xs : Code E) := sweep (mark 0 [] xs) 0 xs

def trim (pos : Nat) : Code E → Code E
  | [] => []
  | i :: xs =>
    let tail := trim (pos+1) xs
    if doomed pos i xs then tail else i :: tail

theorem lower_bound (xs : Code E) (pos n : Nat) (m : n ∈ dead pos xs) : pos ≤ n := by
  induction xs generalizing pos with
  | nil => contradiction
  | cons i xs ih =>
    rw [dead] at m
    split at m
    · rcases List.mem_cons.mp m with rfl | mem
      · exact Nat.le_refl _
      · have := ih _ mem; omega
    · have := ih _ m; omega

theorem filtered (pos : Nat) {marked : List Nat}
    (mask : ∀ n, pos ≤ n → (n ∈ marked ↔ n ∈ dead pos xs)) :
    sweep marked pos xs = trim pos xs := by
  induction xs generalizing pos with
  | nil => rfl
  | cons i xs ih =>
    have tail : ∀ n, pos+1 ≤ n → (n ∈ marked ↔ n ∈ dead (pos+1) xs) := by
      intro n le
      rw [mask n (by omega), dead]
      split <;> simp [show n ≠ pos by omega]
    have head : marked.contains pos = doomed pos i xs := by
      have miss : pos ∉ dead (pos+1) xs := fun mem => by have := lower_bound xs _ _ mem; omega
      apply Bool.eq_iff_iff.mpr
      rw [List.contains_iff_mem, mask _ (Nat.le_refl _), dead]
      split <;> simp_all
    rw [sweep, trim, head, ih _ tail]

theorem eliminates (xs : Code E) : eliminate xs = trim 0 xs :=
  filtered _ (fun n _ => bits n _)

#print axioms filtered
#print axioms eliminates
end Optimizer.Mir.Memory.Overwrite

namespace Optimizer.Mir.Memory.Overwrite
open MirDce Projected

def ExceptArea (a : Area) (m n : Heap) := ∀ i, ¬a.contains i → m i = n i

variable {E : Type} {m n : Heap} {a b : Area} {t : Item} {pos : Nat} {xs : Code E}

theorem overwritten (diff : ExceptArea a m n) (h : b.covers a) (v : Word) :
    b.store m v = b.store n v := by
  funext i
  simp only [Area.store]
  split
  · rfl
  · rename_i miss; exact diff i (fun hit => miss (Area.within h hit))

theorem untouched (diff : ExceptArea a m n) (b : Area) (v : Word) :
    ExceptArea a (b.store m v) (b.store n v) := by
  intro i miss
  simp only [Area.store, diff i miss]

theorem delayed (diff : ExceptArea t.area m n) (h : dies t pos xs = true)
    (e : E) (snap r : File) : exec snap (ops xs) ((m,e),r) = exec snap (ops xs) ((n,e),r) := by
  induction xs generalizing m n pos r with
  | nil => contradiction
  | cons i xs ih =>
    rw [dies, Bool.and_eq_true, Bool.or_eq_true, Bool.and_eq_true] at h
    rw [ops, List.map_cons, exec_cons, exec_cons snap _ _ ((n,e),r)]
    rcases h.2 with cover | ⟨safe, later⟩
    · cases i <;> try contradiction
      case store b x =>
        have included : b.covers t.area := by simpa [covered, arm_cover, Area.covers] using cover
        rw [store_step, store_step, overwritten diff included]
    · cases i <;> try contradiction
      case store b x =>
        rw [store_step, store_step]; exact ih (untouched diff _ _) later _
      case load d b =>
        have apart : t.area.apart b := by simpa [survives, arm_read, Area.apart] using safe
        have same : b.load m = b.load n := Area.load_eq fun i hit =>
          diff _ fun inside => Area.separate apart inside hit
        change exec snap _ ((m,e),MirDce.write r (some d) (b.load m)) =
          exec snap _ ((n,e),MirDce.write r (some d) (b.load n))
        rw [same]; exact ih diff later _
      case «calc» d expr =>
        change exec snap _ (MirDce.step snap (Arithmetic.code d expr) ((m,e),r)) =
          exec snap _ (MirDce.step snap (Arithmetic.code d expr) ((n,e),r))
        rw [Arithmetic.evaluates, Arithmetic.evaluates]; exact ih diff later _
      all_goals exact ih diff later _

theorem invisible (h : dies t pos xs = true) (m : Heap) (v : Word) (e : E) (snap r : File) :
    exec snap (ops xs) ((t.area.store m v,e),r) = exec snap (ops xs) ((m,e),r) :=
  delayed (fun _ absent => if_neg absent) h e snap r

#print axioms overwritten
#print axioms delayed
#print axioms invisible
end Optimizer.Mir.Memory.Overwrite

namespace Optimizer.Mir.Memory.Overwrite
open MirDce Flow Uses

variable {E : Type} {s : Scope} {xs : Code E}

theorem edits (pos : Nat) (xs : Code E) : Edits (ops xs) (ops (trim pos xs)) := by
  induction xs generalizing pos with
  | nil => exact .nil
  | cons i xs ih =>
    rw [trim]
    split
    · rename_i hit
      cases i <;> try contradiction
      case store a x => exact .erase (store_silent a x) (ih _)
    · exact .cons (.same _) (ih _)

theorem defined (pos : Nat) (uses : Defined s (ops xs)) : Defined s (ops (trim pos xs)) := by
  induction xs generalizing s pos with
  | nil => trivial
  | cons i xs ih =>
    rw [trim]
    split
    · rename_i hit
      cases i <;> try contradiction
      case store a x =>
        have eq : add s (Inst.store (E := E) a x).op = s := by
          funext d; simp [add, Inst.op, Inst.lower, Arithmetic.Inst.op, Arithmetic.Inst.lower,
            Branch.lower, destination]
        have later := uses.2
        rw [eq] at later
        exact ih _ later
    · exact ⟨uses.1, ih _ uses.2⟩

theorem execute (pos : Nat) (xs : Code E) (snap : File) (s : State (World E)) :
    exec snap (ops (trim pos xs)) s = exec snap (ops xs) s := by
  induction xs generalizing pos s with
  | nil => rfl
  | cons i xs ih =>
    rw [trim, show ops (i :: xs) = i.op :: ops xs from rfl, exec_cons]
    split
    · rename_i hit
      cases i <;> try contradiction
      case store a x =>
        obtain ⟨⟨m,e⟩,r⟩ := s
        rw [store_step, ih]
        exact (invisible (t := ⟨a,pos⟩) (pos := pos+1) hit m (r x) e snap r).symm
    · rw [ops, List.map_cons, exec_cons]; exact ih _ _

theorem correct (p : Program E) : Correct p eliminate := by
  refine ⟨rfl, ?_, ?_, ?_⟩
  · intro xs; rw [eliminates]; exact edits _ _
  · intro b s h
    rw [eliminates]; apply defined
    rw [← ops_eq]; exact h.uses
  · intro b s h e snap r
    rw [eliminates]; exact execute _ _ _ _

theorem all_inputs {g : Graph} {p : Program E} (pre : SSA g (source p)) (pc : World E → Nat) :
    trace pc (source (p.map eliminate)) = trace pc (source p) :=
  (correct p).all_inputs pre pc

#print axioms edits
#print axioms defined
#print axioms execute
#print axioms correct
#print axioms all_inputs
end Optimizer.Mir.Memory.Overwrite

namespace Optimizer.Mir.Memory
open MirDce Flow

inductive Phase where
  | narrow | forward | eliminate

variable {E : Type} {p : Program E} {g : Graph} {c : Control (World E)}

def step (p : Program E) : Phase → Program E
  | .narrow => Narrow.run p
  | .forward => p.map (Forward.scan 0 [])
  | .eliminate => p.map Overwrite.eliminate

def run (p : Program E) (xs : List Phase) := xs.foldl step p

theorem one (h : SSA g (source p)) (pc : World E → Nat) (pass : Phase) :
    SSA g (source (step p pass)) ∧
    (Routes g (source p) c → Routes g (source (step p pass)) c) ∧
    trace pc (source (step p pass)) = trace pc (source p) := by
  cases pass with
  | narrow =>
    have same := Narrow.preserves h.unique
    exact ⟨same.ssa h, same.routes, same.trace_eq pc⟩
  | forward =>
    have safe := Forward.correct p
    exact ⟨safe.ssa h, safe.preserves.routes, safe.all_inputs h pc⟩
  | eliminate =>
    have safe := Overwrite.correct p
    exact ⟨safe.ssa h, safe.preserves.routes, safe.all_inputs h pc⟩

theorem result (h : SSA g (source p)) (pc : World E → Nat) (xs : List Phase) :
    SSA g (source (run p xs)) ∧
    (Routes g (source p) c → Routes g (source (run p xs)) c) ∧
    trace pc (source (run p xs)) = trace pc (source p) := by
  induction xs generalizing p with
  | nil => exact ⟨h,id,rfl⟩
  | cons pass rest ih =>
    obtain ⟨ssa,ctrl,equal⟩ := one (c := c) h pc pass
    obtain ⟨last,keep,tail⟩ := ih ssa
    exact ⟨last, fun r => keep (ctrl r), tail.trans equal⟩

/-- Order inside mir_opt::memory::run, including indexed and masked loads. -/
theorem all_inputs (h : SSA g (source p)) (pc : World E → Nat) :
    trace pc (source (run p [.narrow,.forward])) = trace pc (source p) := by
  exact (result (c := ⟨pc,fun _ => none⟩) h pc _).2.2

theorem pipeline (h : SSA g (source p)) (ctrl : Routes g (source p) c)
    (xs : List Phase) (arithmetic : List (Arithmetic.Phase .arm64))
    (rounds : Nat) (tail : List (Optimization.Phase .arm64)) :
    let q := Optimization.run (Copies.typed .arm64 rounds
      (Arithmetic.lower (Arithmetic.run (lower (run p xs)) arithmetic))) tail
    Optimization.Legal .arm64 q ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (Branch.source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  obtain ⟨ok,paths,same⟩ := result (c := c) h c.pc xs
  have legal : Arithmetic.Legal .arm64 (lower (run p xs)) g c :=
    ⟨ok,paths ctrl, by simp⟩
  obtain ⟨post,eq⟩ := Arithmetic.pipeline legal arithmetic rounds tail
  refine ⟨post, fun e entry r n => ?_⟩
  rw [eq _ entry, same]

#print axioms one
#print axioms result
#print axioms all_inputs
#print axioms pipeline
end Optimizer.Mir.Memory

namespace Optimizer.Mir.Memory.Examples
open MirDce Flow

private def changed : Code Unit :=
  [.store ⟨-2,.w⟩ 0, .load 1 ⟨-1,.h⟩, .store ⟨-2,.w⟩ 1]

theorem order_matters :
    (Overwrite.eliminate changed).length = 3 ∧
    (match Overwrite.eliminate (Forward.scan 0 [] changed) with
      | [.extract 1 0 8 16, .store ⟨-2,.w⟩ 1] => true
      | _ => false) = true := by decide +kernel

private def q (a : Area) (lsb w : Nat) : Code Unit := [.indexed 1 a 0 4, .extract 2 1 lsb w]

private def bound (p : Program Unit) :=
  match Narrow.run p with
  | (.indexed _ a _ _ :: .extract _ _ b _ :: _) :: _ => some (a,b)
  | _ => none

theorem round_up :
    bound [q ⟨-7,.x⟩ 19 13] = some (⟨-5,.h⟩,3) ∧
    bound [q ⟨0,.x⟩ 8 56] = some (⟨0,.x⟩,8) ∧
    bound [q ⟨2147483647,.x⟩ 8 1] = some (⟨2147483647,.x⟩,8) := by decide +kernel

theorem phi_protects :
    bound [q ⟨0,.x⟩ 24 8, [.barrier (.other (.other
      (.defn 3 true [1] fun _ args => args.headD 0)))]] = some (⟨0,.x⟩,24) := by decide +kernel

private def pair (gap : Code Unit) :=
  .store ⟨0,.b⟩ 0 :: (gap ++ [.store ⟨0,.x⟩ 1])

private def drops (gap : Code Unit) := (Overwrite.eliminate (pair gap)).length < (pair gap).length

theorem lifetime :
    drops (List.replicate 15 (.keep 0)) ∧ ¬ drops (List.replicate 16 (.keep 0)) ∧
    drops [.load 4 ⟨1,.b⟩] ∧ ¬ drops [.load 4 ⟨-1,.h⟩] ∧
    ¬ drops [.peek 2 [5] fun _ _ => 0] ∧
    ¬ drops [.barrier (.other (.other (.effect (some 4) [2] fun e _ => (e,0))))] := by
  unfold drops
  decide +kernel

theorem dirty_high :
    let m := Area.store ⟨-1,.b⟩ (fun _ => false) 0x1234
    Area.load ⟨-1,.b⟩ m = 0x34 ∧ Area.load ⟨-1,.b⟩ m ≠ 0x1234 := by decide +kernel

#print axioms order_matters
#print axioms round_up
#print axioms phi_protects
#print axioms lifetime
#print axioms dirty_high
end Optimizer.Mir.Memory.Examples
