import MirConstantStore

namespace Optimizer.Mir.X86.Window
open MirDce Fusion Uses Projected

structure Triple where
  loc : Location
  loaded : Reg
  stored : Reg
  logical : Logic
  imm : Word
  fits : logical.encode loc.area = some imm

variable {E : Type}

def recognize : Rhs → Option Logic
  | .andImm k => some (.and k)
  | .andImm32 k => some (.and32 k)
  | .orImm k => some (.or k)
  | _ => none

def Triple.before (t : Triple) : Code E :=
  [.load t.loaded t.loc, .calc t.stored (.immediate .x86 t.loaded t.logical.rhs),
    .store t.loc t.stored]

def Triple.after (t : Triple) : Inst E := .direct t.logical.op t.loc t.imm

def detect (uses : Reg → Nat) : Inst E → Inst E → Inst E → Option Triple
  | .load x a, .calc d (.immediate .x86 z rhs), .store b y =>
    if a = b ∧ xUnique (uses x) (uses y) ∧ z = x ∧ d = y then
      match recognize rhs with
      | some u => match ok : u.encode a.area with
        | some k => some ⟨a,x,y,u,k,ok⟩
        | none => none
      | none => none
    else none
  | _,_,_ => none

theorem recognized {rhs : Rhs} {u : Logic} (hit : recognize rhs = some u) : rhs = u.rhs := by
  cases rhs <;> cases hit <;> rfl

theorem detected {n : Reg → Nat} {i j k : Inst E} {t : Triple}
    (h : detect n i j k = some t) :
    [i,j,k] = t.before ∧ n t.loaded = 1 ∧ n t.stored = 1 := by
  unfold detect at h
  split at h <;> try contradiction
  split at h <;> try contradiction
  rename_i guard
  obtain ⟨rfl, once, rfl, rfl⟩ := guard
  rw [x_unique, decide_eq_true_eq] at once
  split at h <;> try contradiction
  rename_i u found
  split at h <;> try contradiction
  cases h
  rw [recognized found]
  exact ⟨rfl,once⟩

def remat (t : Triple) : List (Op (World E)) :=
  [.defn t.loaded false [] fun e _ => t.loc.read e,
   .defn t.stored false [] fun e _ => Mir.eval .x86 (t.loc.read e) t.logical.rhs,
   t.after.op]

/-- Re-evaluating the same non-atomic read in an adjacent, effect-free
    sequence cannot change its value. Both temporaries are kept for now. -/
theorem exact_step (t : Triple) (snap : File) (e : World E) (r : File) :
    exec snap (ops t.before) (e,r) = exec snap (remat t) (e,r) := by
  let old := t.loc.read e
  let result := Mir.eval .x86 old t.logical.rhs
  let z := MirDce.write (MirDce.write r (some t.loaded) old) (some t.stored) result
  simp only [ops, Triple.before, Triple.after, List.map_cons, List.map_nil, remat,
    Inst.op, Inst.lower, Arithmetic.Inst.op, Arithmetic.Inst.lower, Arithmetic.emit,
    Branch.lower, Branch.Rhs.inputs, Branch.Rhs.value, Mir.lower, exec, List.headD_cons,
    MirDce.write, Bool.false_eq_true, ↓reduceIte]
  change (t.loc.write e result,MirDce.write z none 0) = ((action t.logical.op t.loc t.imm e).1,_)
  exact Prod.ext (Location.low t.loc e (t.logical.correct t.fits old)).symm rfl

#print axioms detected
#print axioms exact_step
end Optimizer.Mir.X86.Window

namespace Optimizer.Mir.X86.Window
open MirDce Fusion

inductive Piece (E : Type) where
  | keep (i : Inst E)
  | fused (t : Triple)

variable {E : Type}

def Piece.original : Piece E → Code E
  | .keep i => [i]
  | .fused t => t.before

def Piece.expanded : Piece E → List (Op (World E))
  | .keep i => [i.op]
  | .fused t => remat t

def Piece.emit : Piece E → Inst E
  | .keep i => i
  | .fused t => t.after

def Piece.erase : Piece E → List Reg
  | .keep _ => []
  | .fused t => [t.loaded,t.stored]

def scan (n : Reg → Nat) : Code E → List (Piece E)
  | [] => []
  | [i] => [.keep i]
  | [i,j] => [.keep i,.keep j]
  | i :: j :: k :: rest =>
    match detect n i j k with
    | some t => .fused t :: scan n rest
    | none => .keep i :: scan n (j :: k :: rest)

theorem original (n : Reg → Nat) (xs : Code E) :
    (scan n xs).flatMap Piece.original = xs ∧ ∀ d ∈ (scan n xs).flatMap Piece.erase, n d = 1 := by
  induction xs using scan.induct n with
  | case1 | case2 | case3 => simp [scan,Piece.original,Piece.erase]
  | case4 i j k xs t hit ih =>
    obtain ⟨eq,x,y⟩ := detected hit
    simp [scan,hit,Piece.original,Piece.erase,ih,← eq,x,y]
    simpa [Piece.erase] using ih.2
  | case5 i j k xs miss ih =>
    simp [scan,miss,Piece.original,Piece.erase,ih]
    simpa [Piece.erase] using ih.2

def before (ps : List (Piece E)) := ops (ps.flatMap Piece.original)
def during (ps : List (Piece E)) := ps.flatMap Piece.expanded
def after (ps : List (Piece E)) := ops (ps.map Piece.emit)

theorem rematerialize (ps : List (Piece E)) (snap : File) (s : State (World E)) :
    exec snap (before ps) s = exec snap (during ps) s := by
  induction ps generalizing s with
  | nil => rfl
  | cons p ps ih =>
    have split : before (p :: ps) = ops p.original ++ before ps := by simp [before,ops]
    rw [split, during,List.flatMap_cons,exec_append,exec_append]
    have head : exec snap (ops p.original) s = exec snap p.expanded s := by
      cases p with
      | keep => rfl
      | fused t => exact exact_step t snap s.1 s.2
    rw [head]
    exact ih _

#print axioms original
#print axioms rematerialize
end Optimizer.Mir.X86.Window

namespace Optimizer.Mir.X86.Window
open MirDce Fusion

variable {E : Type}

theorem single (p : Piece E) :
    uses (ops p.original) = reads p.emit.op ++ p.erase ∧
    uses p.expanded = reads p.emit.op := by
  cases p with
  | keep i => simp [Piece.original,Piece.erase,Piece.emit,Piece.expanded,ops,uses]
  | fused t => exact ⟨rfl,rfl⟩

theorem split (p : Piece E) (ps : List (Piece E)) :
    (uses (before (p :: ps)), uses (during (p :: ps)), uses (after (p :: ps))) =
      (reads p.emit.op ++ p.erase ++ uses (before ps),
       reads p.emit.op ++ uses (during ps), reads p.emit.op ++ uses (after ps)) := by
  have one := single p
  simp only [before, after, during, List.flatMap_cons,List.map_cons,ops,List.map_append,
    uses,List.flatMap_append] at one ⊢
  rw [one.1,one.2]

theorem counts (ps : List (Piece E)) (d : Reg) :
    (uses (before ps)).count d =
      (uses (after ps)).count d + (ps.flatMap Piece.erase).count d ∧
    uses (during ps) = uses (after ps) := by
  induction ps with
  | nil => simp [before,during,after,ops,uses]
  | cons p ps ih =>
    obtain ⟨hb,hd,ha⟩ := (show _ ∧ _ ∧ _ from by simpa only [Prod.mk.injEq] using split p ps)
    rw [hb,hd,ha,ih.2]
    simp only [List.flatMap_cons,List.count_append]
    constructor
    · omega
    · trivial

theorem delete (ps : List (Piece E)) (u : List Reg) (miss : ∀ d ∈ ps.flatMap Piece.erase, d ∉ u) :
    (during ps).filter (MirDce.keep u) = (after ps).filter (MirDce.keep u) := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    have rest := ih (fun d m => miss d (List.mem_append_right _ m))
    have same : (p.expanded.filter (MirDce.keep u)) = [p.emit.op].filter (MirDce.keep u) := by
      cases p with
      | keep => rfl
      | fused t =>
        have x := miss t.loaded (List.mem_cons_self)
        have y := miss t.stored (List.mem_cons_of_mem _ List.mem_cons_self)
        simp only [Piece.expanded, remat, List.filter_cons, MirDce.keep, List.contains_iff_mem,
          x, y, ↓reduceIte]
        rfl
    change List.filter _ (p.expanded ++ during ps) = List.filter _ ([p.emit.op] ++ after ps)
    rw [List.filter_append, List.filter_append,same,rest]

#print axioms single
#print axioms counts
#print axioms delete
end Optimizer.Mir.X86.Window

namespace Optimizer.Mir.X86.Window
open MirDce Fusion

variable {E : Type}

def plan (E : Type) : Plan (List (Piece E)) (World E) :=
  ⟨before,during,after,uses ∘ after,List.flatMap Piece.erase⟩

def run (p : Program E) (n : Reg → Nat) := p.map fun b => (scan n b).map Piece.emit

theorem original_eq (p : Program E) (n : Reg → Nat) :
    (p.map (scan n)).map (plan E).before = source p := by
  rw [source_eq,List.map_map]
  apply List.map_congr_left
  intro b _
  change ops ((scan n b).flatMap Piece.original) = ops b
  rw [(original _ _).1]

theorem checked {p : Program E} {n : Reg → Nat}
    (ok : ∀ d, n d = (used (source p)).count d) :
    Checked (plan E) (p.map (scan n)) := by
  constructor
  · intro ps m d hit
    obtain ⟨xs,_,rfl⟩ := List.mem_map.mp m
    rw [original_eq,← ok]
    exact (original n xs).2 d hit
  · exact fun ps _ d => (counts ps d).1
  · intro ps _
    change uses (during ps) ⊆ uses (after ps)
    rw [(counts ps 0).2]; exact List.Subset.refl _
  · exact fun _ _ => List.Subset.refl _
  · exact fun ps _ => delete ps
  · exact fun ps _ s => rematerialize ps s.2 s

theorem all_inputs {p : Program E} {n : Reg → Nat} (pc : World E → Nat)
    (ok : ∀ d, n d = (used (source p)).count d) :
    trace pc (source (run p n)) = trace pc (source p) := by
  have eq := Fusion.sound (plan E) (p.map (scan n)) pc (checked ok)
  rw [original_eq] at eq
  rw [source_eq,run,List.map_map]
  rw [List.map_map] at eq
  exact eq

#print axioms original_eq
#print axioms checked
#print axioms all_inputs
end Optimizer.Mir.X86.Window

namespace Optimizer.Mir.X86.Index
open MirDce Flow Uses Projected

structure Table where
  adds : Reg → Option (Reg × BitVec 32)
  shifts : Reg → Option (Reg × BitVec 8)

def empty : Table := ⟨fun _ => none, fun _ => none⟩

def adjust (u : List Reg) (t : Table) (a : Address) : Address :=
  match t.adds a.index with
  | some (src,d) =>
    match xDisp (u.count a.index) a.offset d.toInt a.scale with
    | some off => if Placement.keep a.frame a.offset off then a.displaced src off else a
    | none => a
  | _ => a

def scale (u : List Reg) (t : Table) (a : Address) : Address :=
  if xCanScale a.scale (u.count a.index) then
    match t.shifts a.index with
    | some (src,k) => a.scaled src k
    | none => a
  else a

def fold (u : List Reg) (t : Table) (a : Address) := scale u t (adjust u t a)

structure Valid (t : Table) (s : Scope) (r : File) : Prop where
  adds : ∀ d x k, t.adds d = some (x,k) →
    s d ∧ s x ∧ r d = Mir.eval .x86 (r x) (.addImm k)
  shifts : ∀ d x k, t.shifts d = some (x,k) →
    s d ∧ s x ∧ recordShift k.toNat = true ∧ r d = Mir.eval .x86 (r x) (.shlImm k)

structure Equivalent (s : Scope) (r : File) (a b : Address) : Prop where
  index : s b.index
  address : b.physical (r b.index) = a.physical (r a.index)
  legal : a.encodable → b.encodable

variable {t : Table} {s : Scope} {r : File} {a b z : Address}

theorem start (s : Scope) (r : File) : Valid empty s r :=
  ⟨by intros; contradiction, by intros; contradiction⟩

theorem Equivalent.refl (use : s a.index) : Equivalent s r a a := ⟨use, rfl, id⟩

theorem Equivalent.trans (one : Equivalent s r a b) (two : Equivalent s r b z) :
    Equivalent s r a z :=
  ⟨two.index, two.address.trans one.address, fun h => two.legal (one.legal h)⟩

theorem Valid.adjusted (h : Valid t s r) (use : s a.index) (u : List Reg) :
    Equivalent s r a (adjust u t a) := by
  unfold adjust
  split
  · rename_i x d entry
    obtain ⟨_,src,v⟩ := h.adds _ _ _ entry
    split
    · rename_i off success
      split
      · rename_i keep
        refine ⟨src,?_,fun ok => Address.displacement_ok ok success _⟩
        change Placement.resolve a.frame off ((a.displaced x off).value (r x)) = _
        rw [Placement.stable _ _ _ keep,Address.adjusted success,v]
        rfl
      · exact .refl use
    · exact .refl use
  · exact .refl use

theorem Valid.scaled (h : Valid t s r) (use : s a.index) (u : List Reg) :
    Equivalent s r a (scale u t a) := by
  unfold scale
  split
  · rename_i guard
    split
    · rename_i x k entry
      obtain ⟨_,src,fit,v⟩ := h.shifts _ _ _ entry
      refine ⟨src,?_,fun ok => Address.scale_ok ok fit _⟩
      change Placement.resolve a.frame a.offset ((a.scaled x k).value (r x)) = _
      rw [Address.shifted fit guard,v]
      rfl
    · exact .refl use
  · exact .refl use

theorem Valid.folded (h : Valid t s r) (use : s a.index) (u : List Reg) :
    Equivalent s r a (fold u t a) :=
  let one := h.adjusted use u
  one.trans (h.scaled one.index u)

#print axioms Valid.adjusted
#print axioms Valid.scaled
#print axioms Valid.folded
end Optimizer.Mir.X86.Index

namespace Optimizer.Mir.X86.Index
open MirDce Flow Uses Projected

variable {E : Type} {t : Table} {s : Scope} {r q : File} {i : Inst E}

def record (t : Table) : Inst E → Table
  | .calc d (.immediate .x86 x (.addImm k)) =>
    {t with adds := fun j => if j = d then some (x,k) else t.adds j}
  | .calc d (.immediate .x86 x (.shlImm k)) =>
    if recordShift k.toNat then
      {t with shifts := fun j => if j = d then some (x,k) else t.shifts j}
    else t
  | _ => t

def replace (u : List Reg) (t : Table) : Inst E → Inst E
  | .indexed d a env access => .indexed d (fold u t a) env access
  | i => i

theorem edit (u : List Reg) (t : Table) (i : Inst E) :
    Edit i.op (replace u t i).op := by
  cases i <;> try exact .same _
  exact .pure _ _ _ _ _

theorem Valid.visit (ok : Valid t s r) (args : ∀ x ∈ ordinary i.op, s x)
    (fresh : ∀ x, destination i.op = some x → ¬s x) (set : Arithmetic.Cse.Update i.lower r q) :
    Valid (record t i) (add s i.op) q := by
  have same (x) (h : s x) := set.1 x (fun eq => fresh x eq h)
  have old : Valid t (add s i.op) q := by
    constructor
    · intro d x k hit
      obtain ⟨live,src,v⟩ := ok.adds _ _ _ hit
      exact ⟨.inl live,.inl src, by rw [same _ live,same _ src,v]⟩
    · intro d x k hit
      obtain ⟨live,src,fit,v⟩ := ok.shifts _ _ _ hit
      exact ⟨.inl live,.inl src,fit,by rw [same _ live,same _ src,v]⟩
  unfold record
  split
  · rename_i d x k
    refine ⟨?_,old.shifts⟩
    intro b y n hit
    change (if b = d then some (x,k) else t.adds b) = _ at hit
    split at hit
    · subst b; cases hit
      have src := args x List.mem_cons_self
      refine ⟨.inr rfl, .inl src, ?_⟩
      rw [same _ src]
      exact set.2 d (.immediate .x86 x (.addImm k)) rfl
    · exact old.adds _ _ _ hit
  · rename_i d x k
    split
    · rename_i fit
      refine ⟨old.adds,?_⟩
      intro b y n hit
      change (if b = d then some (x,k) else t.shifts b) = _ at hit
      split at hit
      · subst b; cases hit
        have src := args x List.mem_cons_self
        refine ⟨.inr rfl,.inl src,fit,?_⟩
        rw [same _ src]
        exact set.2 d (.immediate .x86 x (.shlImm k)) rfl
      · exact old.shifts _ _ _ hit
    · exact old
  · exact old

theorem Valid.result (ok : Valid t s r) (args : ∀ x ∈ ordinary i.op, s x) (u : List Reg) :
    (∀ x ∈ ordinary (replace u t i).op, s x) ∧ ∀ e snap,
    MirDce.step snap (replace u t i).op (e,r) = MirDce.step snap i.op (e,r) := by
  cases i <;> try exact ⟨args,fun _ _ => rfl⟩
  case indexed d a env access =>
    have folded := ok.folded (a := a) (args a.index List.mem_cons_self) u
    constructor
    · change ∀ x ∈ [(fold u t a).index], s x
      simpa using folded.index
    · intro e snap
      change (e,MirDce.write r (some d) (access e ((fold u t a).physical (r (fold u t a).index)))) = _
      rw [folded.address]
      rfl

#print axioms edit
#print axioms Valid.visit
#print axioms Valid.result
end Optimizer.Mir.X86.Index

namespace Optimizer.Mir.X86.Index
open MirDce Flow Uses

variable {E : Type} {t : Table} {s : Scope} {r : File} {xs : Code E} {p : Program E} {g : Graph}

def scan (u : List Reg) (t : Table) : Code E → Code E
  | [] => []
  | i :: xs => replace u t i :: scan u (record t i) xs

def run (p : Program E) := p.map (scan (used (source p)) empty)

theorem edits (u : List Reg) (t : Table) (xs : Code E) :
    Edits (ops xs) (ops (scan u t xs)) := by
  induction xs generalizing t with
  | nil => exact .nil
  | cons i xs ih => exact .cons (edit _ _ _) (ih _)

theorem ready (ok : Valid t s r) (h : Scoped s xs) (u : List Reg) :
    Defined s (ops (scan u t xs)) := by
  induction xs generalizing s t r with
  | nil => trivial
  | cons i xs ih =>
    obtain ⟨args,new,later⟩ := split_head h
    obtain ⟨q,set⟩ := Arithmetic.Cse.possible i.lower r
    have eq : add s (replace u t i).op = add s i.op := by
      funext x; simp only [add,(edit u t i).dst]
    rw [scan,ops,List.map_cons,Defined,eq]
    exact ⟨(ok.result args u).1,ih (ok.visit args new set) later⟩

theorem execute (ok : Valid t s r) (h : Scoped s xs) (u : List Reg) (snap : File) (e : World E) :
    exec snap (ops (scan u t xs)) (e,r) = exec snap (ops xs) (e,r) := by
  induction xs generalizing s t e r with
  | nil => rfl
  | cons i xs ih =>
    obtain ⟨args,new,later⟩ := split_head h
    rw [scan,ops,List.map_cons,ops,List.map_cons,exec_cons,exec_cons snap i.op,(ok.result args u).2]
    exact ih (ok.visit args new (Arithmetic.Cse.updated _ _ _ _)) later _

theorem at_block (p : Program E) (b : Nat) :
    block (source (run p)) b = ops (scan (used (source p)) empty (body p b)) := by
  rw [block_eq,body,run, List.getElem?_map,body]
  cases p[b]? <;> rfl

theorem changes (p : Program E) : BlockEdits (source p) (source (run p)) := by
  refine ⟨by simp [source_eq,run], fun b => ?_⟩
  rw [at_block,block_eq]; exact edits _ _ _

theorem ssa (pre : SSA g (source p)) : SSA g (source (run p)) := by
  apply (changes p).ssa pre
  intro b
  rw [at_block]
  exact ready (start _ (fun _ => 0)) (scope pre b) _

theorem legal {c : Control (World E)} (pre : Arithmetic.Legal .x86 (lower p) g c) :
    Arithmetic.Legal .x86 (lower (run p)) g c :=
  ⟨ssa pre.ssa, (changes p).routes pre.ctrl, fun eq => (changes p).effects (pre.effects eq)⟩

theorem all_inputs (pre : SSA g (source p)) (pc : World E → Nat) :
    trace pc (source (run p)) = trace pc (source p) := by
  funext n t
  induction n generalizing t with
  | zero => rfl
  | succ n ih =>
    obtain ⟨e,r⟩ := t
    have eq := execute (start _ r) (scope pre (pc e)) (used (source p)) r e
    rw [← at_block, ← block_eq] at eq
    unfold block at eq
    simp only [trace, eq, ih]

#print axioms edits
#print axioms ready
#print axioms execute
#print axioms ssa
#print axioms legal
#print axioms all_inputs
end Optimizer.Mir.X86.Index

namespace Optimizer.Mir.X86
open MirDce Flow Arithmetic.Constants

variable {E : Type} {p : Program E} {g : Graph} {c : Control (World E)} {e : World E}

/-- Both parts share the initial counts with adjustments for constant
    stores. Dead constants are pruned only if at least one store changed. -/
def direct (p : Program E) :=
  let t := seeds .x86 (lower p)
  let n := Store.counts t p
  let changed := !(Store.erased t p).isEmpty
  Window.run (Store.cleanup changed n (Store.update t p)) n

/-- The use and constant tables are both built from the input. Only
    source SSA, the CFG and the entry conditions have to be supplied. -/
theorem all_inputs (ssa : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (entry : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (direct p)) n (e,r) = trace c.pc (source p) n (e,r) := by
  let t := seeds .x86 (lower p)
  let count := Store.counts t p
  let changed := !(Store.erased t p).isEmpty
  let updated := Store.update t p
  have ok := Store.exact_count t p
  have after (d : Reg) : count d = (used (source (Store.cleanup changed count updated))).count d := by
    rw [Store.reads_eq]
    exact ok _
  unfold direct
  rw [Window.all_inputs c.pc after, Store.cleanup_ok ok]
  exact Store.all_inputs ssa ctrl entry r n

theorem pipeline (ssa : SSA g (source p)) (ctrl : Routes g (source p) c)
    (entry : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (direct (Index.run p))) n (e,r) = trace c.pc (source p) n (e,r) := by
  rw [all_inputs (Index.ssa ssa) ((Index.changes _).routes ctrl).realizes entry,
    Index.all_inputs ssa]

#print axioms all_inputs
#print axioms pipeline
end Optimizer.Mir.X86

namespace Optimizer.Mir.X86.Examples
open MirDce Memory

private def addr (s : Size) : Location := ⟨.sim,⟨-2,s⟩⟩
private def stores (s : Size) (k : Word) (z : Logic) : X86.Program Unit :=
  [[.calc 0 (.literal k), .store (addr s) 0, .load 1 (addr s),
    .calc 2 (.immediate .x86 1 z.rhs), .store (addr s) 2]]

private def result (p : X86.Program Unit) : Option (Word × Update × Word) :=
  match direct p with
  | [[.direct .assign _ k, .direct u _ w]] => some (k,u,w)
  | _ => none

theorem truncation :
    result (stores .b 0x1234 (.and32 0x80ab)) = some (0x34,.and,0xab) ∧
    result (stores .w 0xffffffff (.or 0xff12345678)) = some (0xffffffff,.or,0x12345678) := by
  decide +kernel

theorem sign :
    result (stores .x 0xffffffffffffffff (.and32 0x7fffffff)) =
      some (0xffffffffffffffff,.and,0x7fffffff) ∧
    result (stores .x 0xffffffff (.and32 0x7fffffff)) = none ∧
    result (stores .x 0 (.and32 0x80000000)) = none ∧
    result (stores .x 0 (.or 0xffffffff80000000)) = some (0,.or,0xffffffff80000000) := by
  decide +kernel

theorem also_phi :
    let p := stores .b 1 (.or 3) ++ [[.other (.other
      (.defn 3 true [2] fun _ vs => vs.headD 0))]]
    ((direct p).headD []).length = 4 := by decide +kernel

private def address (offset : Int) :=
  let p : X86.Program Unit := [[.calc 1 (.immediate .x86 0 (.shlImm 2)),
    .calc 2 (.immediate .x86 1 (.addImm 7)),
    .indexed 3 ⟨offset,2,1,none⟩ (some (-2,16)) fun _ a => a]]
  match Index.run p with
  | [[_,_,.indexed 3 a (some (-2,16)) _]] => some a
  | _ => none

theorem combined :
    address (-9) = some ⟨-2,0,4,none⟩ ∧ address 2147483647 = some ⟨2147483647,2,1,none⟩ := by
  decide +kernel

theorem crossing :
    let p : Placement := some ((128,64),0x1000)
    let a : Address := ⟨64,2,4,p⟩
    let t : Index.Table := ⟨fun _ => some (1,16),fun _ => none⟩
    Index.adjust [2] t a = a ∧
    a.physical 0 = 64 ∧ (a.displaced 1 128).physical (-16) = 0xfc0 ∧
    (Index.adjust [2] t {a with offset := 32}).offset = 96 := by
  decide +kernel

#print axioms crossing
#print axioms truncation
#print axioms sign
#print axioms also_phi
#print axioms combined
end Optimizer.Mir.X86.Examples
