import MirDce

/- For every x86 instruction form, enumerate its scalar VReg fields in
   declaration order, descending into sum types. The field named dst is
   the definition. Vector registers have a separate namespace. -/
namespace Optimizer.Mir.Visitor
open MirDce

structure Layout where
  count : Nat
  dst : Option Nat
  readDef : Option Nat
  writeDef : Option Nat
  inputs : List Nat
  updates : List Nat

def Layout.sources (l : Layout) := (List.range l.count).filter (fun k => some k != l.dst)
def Layout.valid (l : Layout) :=
  l.readDef == l.dst && l.writeDef == l.dst &&
  l.inputs == l.sources && l.updates == l.inputs &&
  l.inputs.length ≤ 5 && l.dst.all (fun k => k < l.count)

abbrev Fields := Nat → Reg

def Layout.uses (l : Layout) (v : Fields) := l.inputs.map v
def Layout.dest (l : Layout) (v : Fields) := l.readDef.map v

def subst (old new x : Reg) := if x = old then new else x

def atSlot (i : Nat) (f : Reg → Reg) (v : Fields) : Fields :=
  fun k => if k = i then f (v k) else v k

def Layout.use (l : Layout) (v : Fields) (old new : Reg) :=
  l.updates.foldl (fun s i => atSlot i (subst old new) s) v

def Layout.assign (l : Layout) (v : Fields) (f : Reg → Reg) :=
  match l.writeDef with
  | some i => atSlot i f v
  | none => v

variable {l : Layout} {i : Nat}

theorem members (l : Layout) (i : Nat) :
    i ∈ l.sources ↔ i < l.count ∧ some i ≠ l.dst := by simp [Layout.sources]

theorem valid_fields (h : l.valid = true) :
    l.readDef = l.dst ∧ l.writeDef = l.dst ∧ l.inputs = l.sources ∧ l.updates = l.sources ∧
    l.inputs.length ≤ 5 ∧ ∀ k, l.dst = some k → k < l.count := by
  simp [Layout.valid] at h
  obtain ⟨⟨⟨⟨⟨r,w⟩,inputs⟩,updates⟩,len⟩,bound⟩ := h
  exact ⟨r, w, inputs, updates.trans inputs, len, fun k hk => by simpa [hk] using bound⟩

theorem fold_fields (xs : List Nat) (nd : xs.Nodup) (f : Reg → Reg) (v : Fields) (k : Nat) :
    xs.foldl (fun s i => atSlot i f s) v k = if k ∈ xs then f (v k) else v k := by
  induction xs generalizing v with
  | nil => simp
  | cons i xs ih =>
    obtain ⟨fresh, unique⟩ := List.nodup_cons.mp nd
    rw [List.foldl_cons, ih unique]
    by_cases eq : k = i
    · simp [eq, fresh, atSlot]
    · simp [eq, atSlot]

theorem rewritten (h : l.valid = true) (v : Fields) (old new : Reg) (i : Nat) :
    l.use v old new i = if i < l.count ∧ some i ≠ l.dst then subst old new (v i) else v i := by
  have nd : l.sources.Nodup := List.nodup_range.sublist List.filter_sublist
  rw [Layout.use, (valid_fields h).2.2.2.1, fold_fields _ nd]
  simp only [members]

theorem complete (h : l.valid = true) (v : Fields) (i : Nat) (bound : i < l.count) :
    l.dest v = some (v i) ∨ v i ∈ l.uses v := by
  obtain ⟨r, _, inputs, _⟩ := valid_fields h
  by_cases eq : l.dst = some i
  · exact .inl (by simp [Layout.dest, r, eq])
  · apply Or.inr; unfold Layout.uses; rw [inputs]
    exact List.mem_map_of_mem ((members l i).mpr ⟨bound, Ne.symm eq⟩)

#print axioms valid_fields
#print axioms fold_fields
#print axioms rewritten
#print axioms complete
end Optimizer.Mir.Visitor
