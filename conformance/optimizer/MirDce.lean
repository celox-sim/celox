import Std

/- Models of AArch64 dead_code_eliminate and x86-64 pre-allocation DCE. E contains control
   (including the predecessor), memory, external inputs and the event log.
   An operation can read registers only through its declared operand list.
   A pure definition is total and cannot change E. Calls, stores and
   terminators are effects, including calls that also return a value. -/
namespace Optimizer.MirDce

abbrev Reg := BitVec 32
abbrev Word := BitVec 64
abbrev File := Reg → Word
abbrev State (E : Type) := E × File

inductive Op (E : Type)
  | defn (dst : Reg) (entry : Bool) (src : List Reg) (eval : E → List Word → Word)
  | effect (dst : Option Reg) (src : List Reg) (eval : E → List Word → E × Word)

abbrev Program (E : Type) := List (List (Op E))

variable {E : Type}

def reads : Op E → List Reg
  | .defn _ _ src _ | .effect _ src _ => src

def used (p : Program E) := p.flatten.flatMap reads

def keep (u : List Reg) : Op E → Bool
  | .defn dst _ _ _ => u.contains dst
  | .effect .. => true

def Closed (ops : List (Op E)) (u : List Reg) :=
  ∀ i ∈ ops, keep u i = true → ∀ k ∈ reads i, k ∈ u

def prune (p : Program E) (u : List Reg) := p.map (List.filter (keep u))

def sweep (p : Program E) := prune p (used p)

def dce (p : Program E) : Program E :=
  if (sweep p).flatten.length < p.flatten.length then dce (sweep p) else p
termination_by p.flatten.length
decreasing_by assumption

def write (r : File) (dst : Option Reg) (v : Word) : File :=
  fun k => if some k = dst then v else r k

-- A block starts with its phi definitions, followed by its body and
-- terminator. Every phi reads the same block-entry snapshot. Its evaluator
-- selects the operand corresponding to the predecessor encoded in E.
def exec (snap : File) : List (Op E) → State E → State E
  | [], s => s
  | .defn d entry src f :: rest, (e, r) =>
    let v := f e (src.map (if entry then snap else r))
    exec snap rest (e, write r (some d) v)
  | .effect d src f :: rest, (e, r) =>
    let (e', v) := f e (src.map r)
    exec snap rest (e', write r d v)

-- The final state of every block is observable except for virtual registers.
-- A PC beyond the block table repeats the stopped state.
def trace (pc : E → Nat) (p : Program E) : Nat → State E → List E
  | 0, _ => []
  | n+1, s =>
    let t := exec s.2 (p[pc s.1]?.getD []) s
    t.1 :: trace pc p n t

def Agree (u : List Reg) (r r' : File) := ∀ k ∈ u, r k = r' k

theorem Agree.write {u : List Reg} {r r' : File} (h : Agree u r r')
    (dst : Option Reg) (v : Word) : Agree u (write r dst v) (write r' dst v) := by
  intro k hk
  simp [MirDce.write, h k hk]

theorem block_sound {u : List Reg} {snap snap' : File} (hs : Agree u snap snap')
    (b : List (Op E)) (covered : Closed b u)
    (e : E) (r r' : File) (hr : Agree u r r') :
    let a := exec snap (b.filter (keep u)) (e,r)
    let z := exec snap' b (e,r')
    a.1 = z.1 ∧ Agree u a.2 z.2 := by
  induction b generalizing e r r' with
  | nil => exact ⟨rfl, hr⟩
  | cons i b ih =>
    have here := covered i (by simp)
    have tail := ih (fun j hj => covered j (List.mem_cons_of_mem _ hj))
    cases i with
    | effect d src f =>
      have here := here rfl
      have eq : src.map r = src.map r' :=
        List.map_congr_left (fun k hk => hr k (here k hk))
      simp only [List.filter_cons, keep, ↓reduceIte, exec, eq]
      exact tail _ _ _ (hr.write _ _)
    | defn d entry src f =>
      by_cases hd : d ∈ u
      · have here := here (List.contains_iff_mem.mpr hd)
        have eq : src.map (if entry then snap else r) =
            src.map (if entry then snap' else r') := by
          cases entry
          · exact List.map_congr_left (fun k hk => hr k (here k hk))
          · exact List.map_congr_left (fun k hk => hs k (here k hk))
        simp only [List.filter_cons, keep, List.contains_iff_mem, hd, ↓reduceIte, exec, eq]
        exact tail _ _ _ (hr.write _ _)
      · simp only [List.filter_cons, keep, List.contains_iff_mem, hd, ↓reduceIte, exec]
        apply tail
        intro k hk
        have ne : k ≠ d := fun h => hd (h ▸ hk)
        simp [write, ne, hr k hk]

theorem prune_sound (pc : E → Nat) (p : Program E) (u : List Reg)
    (hclosed : Closed p.flatten u) (n : Nat) (e : E)
    (r r' : File) (hr : Agree u r r') :
    trace pc (prune p u) n (e,r) = trace pc p n (e,r') := by
  induction n generalizing e r r' with
  | zero => rfl
  | succ n ih =>
    let b := p[pc e]?.getD []
    have covered : Closed b u := by
      intro i hi
      apply hclosed i
      apply List.mem_flatten.mpr
      unfold b at hi
      cases he : p[pc e]? with
      | none => simp [he] at hi
      | some l => exact ⟨l, List.mem_of_getElem? he, by simpa [he] using hi⟩
    have h := block_sound hr b covered e r r' hr
    have fetch : (prune p u)[pc e]?.getD [] = b.filter (keep u) := by
      simp only [prune, List.getElem?_map, b]
      cases p[pc e]? <;> rfl
    simp only [trace, fetch]
    cases ha : exec r (b.filter (keep u)) (e,r) with
    | mk a x =>
      cases hz : exec r' b (e,r') with
      | mk z y =>
        simp only [ha, hz] at h
        obtain ⟨rfl, hxy⟩ := h
        exact congrArg (List.cons _) (ih _ _ _ hxy)

theorem dce_sound (pc : E → Nat) (p : Program E) :
    trace pc (dce p) = trace pc p := by
  rw [dce]
  split
  · rw [dce_sound pc (sweep p)]
    funext n s
    have closed : Closed p.flatten (used p) :=
      fun i hi _ _ hk => List.mem_flatMap.mpr ⟨i, hi, hk⟩
    exact prune_sound pc p (used p) closed n s.1 s.2 s.2 (fun _ _ => rfl)
  · rfl
termination_by p.flatten.length
decreasing_by assumption

/-- The length test stops precisely when the Rust retain loops remove nothing. -/
theorem dce_fixed (p : Program E) : sweep (dce p) = dce p := by
  rw [dce]
  split
  · exact dce_fixed (sweep p)
  · rename_i done
    rw [sweep, prune, ← List.filter_flatten] at done
    have same := Nat.le_antisymm (List.length_filter_le _ _) (Nat.le_of_not_lt done)
    have kept := List.length_filter_eq_length_iff.mp same
    calc
      sweep p = p.map id := by
        apply List.map_congr_left
        intro b hb
        exact List.filter_eq_self.mpr fun i hi =>
          kept i (List.mem_flatten.mpr ⟨b, hb, hi⟩)
      _ = p := List.map_id _
termination_by p.flatten.length
decreasing_by assumption

/-- Batch version of x86-64 dependency marking. Start with an empty live
    set, so only observable roots qualify in the first batch. Process each
    definition once its result is needed, adding all inputs including phi
    sources. An unobserved cycle never qualifies. -/
def pending (ops : List (Op E)) (u : List Reg) := ops.filter fun i => !keep u i

def extend (ops : List (Op E)) (u : List Reg) :=
  u ++ (ops.filter (keep u)).flatMap reads

def mark (ops : List (Op E)) (u : List Reg) : List Reg :=
  if (pending ops u).length < ops.length then mark (pending ops u) (extend ops u)
  else u
termination_by ops.length
decreasing_by assumption

theorem mark_closed (ops : List (Op E)) (u : List Reg) :
    u ⊆ mark ops u ∧ Closed ops (mark ops u) := by
  rw [mark]
  split
  · obtain ⟨incl, closed⟩ := mark_closed (pending ops u) (extend ops u)
    refine ⟨fun _ hk => incl (List.mem_append_left _ hk), ?_⟩
    intro i hi h k hk
    by_cases live : keep u i = true
    · apply incl
      exact List.mem_append_right _ (List.mem_flatMap.mpr
        ⟨i, List.mem_filter.mpr ⟨hi, live⟩, hk⟩)
    · exact closed i (List.mem_filter.mpr ⟨hi, by simp [live]⟩) h k hk
  · rename_i done
    have same := Nat.le_antisymm (List.length_filter_le _ _) (Nat.le_of_not_lt done)
    have none := List.length_filter_eq_length_iff.mp same
    refine ⟨fun _ hk => hk, ?_⟩
    intro i hi h
    have bad := none i hi
    simp [h] at bad
termination_by ops.length
decreasing_by assumption

/-- No registers outside a closed superset of the initial roots are marked. -/
theorem mark_least (ops : List (Op E)) (u v : List Reg)
    (sub : u ⊆ v) (closed : Closed ops v) : mark ops u ⊆ v := by
  rw [mark]
  split
  · apply mark_least (pending ops u) (extend ops u) v
    · intro k hk
      rcases List.mem_append.mp hk with h | h
      · exact sub h
      · obtain ⟨i, hi, hread⟩ := List.mem_flatMap.mp h
        obtain ⟨hi, hkeep⟩ := List.mem_filter.mp hi
        apply closed i hi _ k hread
        cases i with
        | effect => rfl
        | defn => exact List.contains_iff_mem.mpr (sub (List.contains_iff_mem.mp hkeep))
    · exact fun i hi => closed i (List.mem_filter.mp hi).1
  · exact sub
termination_by ops.length
decreasing_by assumption

def markSweep (p : Program E) := prune p (mark p.flatten [])

theorem mark_sound (pc : E → Nat) (p : Program E) :
    trace pc (markSweep p) = trace pc p := by
  funext n s
  exact prune_sound pc p _ (mark_closed p.flatten []).2 n s.1 s.2 s.2 (fun _ _ => rfl)

#print axioms mark_least
#print axioms mark_sound
#print axioms dce_sound
#print axioms dce_fixed
end Optimizer.MirDce
