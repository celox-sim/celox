import MirCse
import MirNativePass

/- Constant deduplication on x86. Only the aliases introduced in this
   scan are removed. In particular, input Movs are opaque here. -/
namespace Optimizer.Mir.Native.Dedup
open MirDce Flow Uses
open Optimizer.Mir.Arithmetic.Cse
variable {E : Type} {i : Arithmetic.Inst E} {xs : List (Arithmetic.Inst E)}
  {s : Scope} {r : File}

abbrev Cache := Word → Option Reg
def empty : Cache := fun _ => none

def literal : Arithmetic.Inst E → Option (Reg × Word)
  | .calc d (.literal v) => some (d,v)
  | _ => none

theorem recognized {d v} (hit : literal i = some (d,v)) :
    i = .calc d (.literal v) := by
  unfold literal at hit
  split at hit <;> simp_all

/-- The copy is a proof intermediate. Rust records an alias and
    subsequently erases the duplicate instruction. -/
def visit (c : Cache) (i : Arithmetic.Inst E) : Cache × Branch.Inst E :=
  match literal i with
  | none => (c,.other i.op)
  | some (d,v) =>
    match c v with
    | some x =>
      let alias := Projected.Dedup.pair d x
      (c,.assign .x86 alias.1 alias.2 .mov)
    | none => (fun w => if w = v then some d else c w, .other i.op)

def scan (c : Cache) : List (Arithmetic.Inst E) → List (Branch.Inst E)
  | [] => []
  | i :: is => (visit c i).2 :: scan (visit c i).1 is

def ops (c : Cache) (is : List (Arithmetic.Inst E)) := (scan c is).map Branch.lower

def ValidCache (c : Cache) (s : Scope) (r : File) :=
  ∀ v x, c v = some x → s x ∧ r x = v

variable {c : Cache}

theorem edit (c : Cache) (i : Arithmetic.Inst E) :
    Flow.Edit i.op (Branch.lower (visit c i).2) := by
  unfold visit
  split
  · exact .same _
  · rename_i d v hit
    have eq := recognized hit
    subst i
    split
    · exact .pure ..
    · exact .same _

theorem edits (c : Cache) (xs : List (Arithmetic.Inst E)) :
    Edits (xs.map Arithmetic.Inst.op) (ops c xs) := by
  induction xs generalizing c with
  | nil => exact .nil
  | cons i xs ih => exact .cons (edit c i) (ih _)

theorem advance (h : ValidCache c s r)
    (fresh : ∀ d, destination i.op = some d → ¬s d)
    (args : ∀ x ∈ ordinary i.op, s x) (e : E) (snap : File) :
    let j := Branch.lower (visit c i).2
    (∀ x ∈ ordinary j, s x) ∧
    MirDce.step snap j (e,r) = MirDce.step snap i.op (e,r) ∧
    ValidCache (visit c i).1 (add s i.op) (MirDce.step snap i.op (e,r)).2 := by
  have past : ValidCache c (add s i.op) (MirDce.step snap i.op (e,r)).2 := by
    intro v x found
    obtain ⟨used,eq⟩ := h v x found
    exact ⟨.inl used, (unchanged (fun dest => fresh x dest used)).trans eq⟩
  unfold visit
  split
  · exact ⟨args,rfl,past⟩
  · rename_i d v hit
    have eq := recognized hit
    subst i
    split
    · rename_i x found
      obtain ⟨available,value⟩ := h v x found
      refine ⟨?_,?_,past⟩
      · change ∀ y ∈ [x], s y
        simpa using available
      · change (e, MirDce.write r (some d) (r x)) = (e, MirDce.write r (some d) v)
        rw [value]
    · refine ⟨args,rfl,?_⟩
      intro w x member
      change (if w = v then some d else c w) = some x at member
      split at member
      · subst w
        cases member
        exact ⟨.inr rfl,by simp [MirDce.step,Arithmetic.Inst.op,Arithmetic.Inst.lower,
          Arithmetic.emit,Branch.lower,exec,MirDce.write]⟩
      · exact past w x member

theorem local_ok (ok : Scoped s xs) (cache : ValidCache c s r) (e : E) (snap : File) :
    Defined s (ops c xs) ∧ exec snap (ops c xs) (e,r) =
      exec snap (xs.map Arithmetic.Inst.op) (e,r) := by
  induction xs generalizing c s r e with
  | nil => exact ⟨trivial,rfl⟩
  | cons i xs ih =>
    obtain ⟨args,fresh,tail⟩ := ok.split
    obtain ⟨uses,same,next⟩ := advance cache fresh args e snap
    obtain ⟨valid,eq⟩ := ih tail next (MirDce.step snap i.op (e,r)).1
    have scopes : add s (Branch.lower (visit c i).2) = add s i.op := by
      funext; simp only [add,(edit c i).dst]
    refine ⟨⟨uses,scopes.symm ▸ valid⟩,?_⟩
    rw [show ops c (i::xs) = Branch.lower (visit c i).2 :: ops (visit c i).1 xs from rfl,
      List.map_cons, exec_cons, exec_cons, same]
    exact eq

#print axioms recognized
#print axioms edits
#print axioms advance
#print axioms local_ok
end Optimizer.Mir.Native.Dedup

namespace Optimizer.Mir.Native.Dedup
open MirDce Flow Uses
variable {E : Type} {p : Arithmetic.Program E} {g : Graph}
  {xs : List (Arithmetic.Inst E)} {s : Scope} {c : Cache}

def staged (p : Arithmetic.Program E) := p.map (scan empty)
def moves (p : Arithmetic.Program E) := Branch.source (staged p)
def full : Copies.Info := fun _ => 0xffffffffffffffff
def links (p : Arithmetic.Program E) := Copies.table .x86 full (staged p)
def renameTo (p : Arithmetic.Program E) (d : Reg) := Projected.Dedup.operand (links p) d
def live (p : Arithmetic.Program E) (d : Reg) := Projected.Dedup.keep (links p) d

theorem block_moves (p : Arithmetic.Program E) (b : Nat) :
    block (moves p) b = ops empty (Arithmetic.body p b) := by
  rw [block,moves,Branch.source,staged,List.getElem?_map,List.getElem?_map,Arithmetic.body]
  cases p[b]? <;> rfl

theorem change (p : Arithmetic.Program E) : BlockEdits (Arithmetic.source p) (moves p) := by
  refine ⟨by simp [moves,Branch.source,staged,Arithmetic.source_eq], fun b => ?_⟩
  rw [block_moves,Arithmetic.block_eq]
  exact edits _ _

theorem defined (ok : Arithmetic.Cse.Scoped s xs)
    (available : ∀ v x, c v = some x → s x) : Defined s (ops c xs) := by
  induction xs generalizing s c with
  | nil => trivial
  | cons i xs ih =>
    obtain ⟨args,_,tail⟩ := ok.split
    have scopes : add s (Branch.lower (visit c i).2) = add s i.op := by
      funext; simp only [add,(edit c i).dst]
    rw [show ops c (i::xs) = Branch.lower (visit c i).2 :: ops (visit c i).1 xs from rfl,
      Defined, scopes]
    have prior : ∀ v x, c v = some x → add s i.op x :=
      fun v x hit => .inl (available v x hit)
    unfold visit
    split
    · exact ⟨args,ih tail prior⟩
    · rename_i d v hit
      have eq := recognized hit
      subst i
      split
      · rename_i x found
        refine ⟨?_,ih tail prior⟩
        change ∀ y ∈ [x], s y
        simpa using available v x found
      · refine ⟨args,ih tail ?_⟩
        intro w x found
        change (if w = v then some d else c w) = some x at found
        split at found
        · cases found; exact .inr rfl
        · exact prior w x found

theorem legal (h : SSA g (Arithmetic.source p)) : SSA g (moves p) := by
  apply (change p).ssa h
  intro b
  rw [block_moves]
  exact defined (Arithmetic.Cse.scope_at h b) (by simp [empty])

theorem same (h : SSA g (Arithmetic.source p)) (pc : E → Nat) :
    trace pc (moves p) = trace pc (Arithmetic.source p) := by
  funext n state
  induction n generalizing state with
  | zero => rfl
  | succ n ih =>
    obtain ⟨e,r⟩ := state
    have eq := (local_ok (c := empty) (r := r) (Arithmetic.Cse.scope_at h (pc e))
      (by simp [ValidCache,empty]) e r).2
    rw [← block_moves, ← Arithmetic.block_eq] at eq
    unfold block at eq
    simp only [trace,eq,ih]

def Seed (x : Reg) (i : Branch.Inst E) :=
  Copies.dst i = some x ∧ Copies.candidate .x86 full i = none

/-- Every target already denotes the first LoadImm in this block.
    No recursive walk through the aliases is necessary. -/
theorem earlier {i : Branch.Inst E} {x}
    (m : i ∈ scan c xs) (hit : Copies.candidate .x86 full i = some x) :
    (∃ v, c v = some x) ∨ ∃ j ∈ scan c xs, Seed x j := by
  induction xs generalizing c with
  | nil => contradiction
  | cons a xs ih =>
    rw [scan] at m ⊢
    rcases List.mem_cons.mp m with rfl|later
    · left
      unfold visit at hit
      split at hit
      · contradiction
      · rename_i d v _
        split at hit
        · rename_i y found
          simp [Copies.candidate,Projected.Dedup.dedup_pair] at hit
          exact ⟨v,by simp_all⟩
        · contradiction
    · rcases ih later with ⟨v,found⟩|⟨j,mj,seed⟩
      · unfold visit at found ⊢
        split at found
        · exact .inl ⟨v,found⟩
        · rename_i d w first
          have eq := recognized first
          subst a
          split at found
          · exact .inl ⟨v,found⟩
          · change (if v = w then some d else c v) = some x at found
            split at found
            · cases found
              right
              exact ⟨_,List.mem_cons_self,rfl,rfl⟩
            · exact .inl ⟨v,found⟩
      · exact .inr ⟨j,List.mem_cons_of_mem _ mj,seed⟩

theorem terminal (h : SSA g (Arithmetic.source p)) {x d : Reg} (edge : links p d = some x) :
    links p x = none := by
  have ok := legal h
  have defn := Copies.covered .x86 full (staged p) d (by change links p d ≠ none; simp [edge])
  rw [← Copies.input_defs] at defn
  obtain ⟨i,m,dst⟩ := List.mem_filterMap.mp defn
  unfold links at edge ⊢
  rw [Copies.lookup .x86 full ok m dst] at edge
  obtain ⟨row,inside,mem⟩ := List.mem_flatten.mp m
  obtain ⟨is,here,rfl⟩ := List.mem_map.mp inside
  rcases earlier mem edge with ⟨_,bad⟩|⟨j,mj,hd,root⟩
  · contradiction
  · have jm : j ∈ (staged p).flatten :=
      List.mem_flatten.mpr ⟨_,List.mem_map_of_mem here,mj⟩
    exact (Copies.lookup .x86 full ok jm hd).trans root

theorem via (h : SSA g (Arithmetic.source p)) : Aliases.Resolves (links p) (renameTo p) := by
  intro d
  rw [renameTo,Projected.Dedup.dedup_operand]
  cases eq : links p d with
  | none => exact ⟨_,.stop eq⟩
  | some x => exact ⟨_,.step eq (.stop (terminal h eq))⟩

#print axioms change
#print axioms legal
#print axioms same
#print axioms earlier
#print axioms terminal
#print axioms via
end Optimizer.Mir.Native.Dedup

namespace Optimizer.Mir.Native.Dedup
open MirDce Flow Uses
variable {E : Type} {p : Arithmetic.Program E} {g : Graph}
  {xs : List (Arithmetic.Inst E)} {s : Scope} {c : Cache}

theorem all_fit (d : Reg) (v : Word) : Copies.fits .x86 full d v := by
  change v ≤ 0xffffffffffffffff
  change v.toNat ≤ 18446744073709551615
  omega

theorem proof (h : SSA g (Arithmetic.source p)) :
    Proven g (moves p) (Copies.fits .x86 full) (links p) := by
  apply Copies.proven (legal h)
  exact ⟨fun _ _ _ => all_fit .., fun _ _ _ _ _ _ _ _ => all_fit ..⟩

def row (p : Arithmetic.Program E) (xs : List (Op E)) :=
  (xs.map (Flow.rename (renameTo p))).filter (retain (links p))

theorem drop_moves (h : SSA g (Arithmetic.source p)) (ok : Arithmetic.Cse.Scoped s xs)
    (available : ∀ v x, c v = some x → s x) (mem : scan c xs ⊆ (staged p).flatten) :
    row p (xs.map Arithmetic.Inst.op) = row p (ops c xs) := by
  induction xs generalizing c s with
  | nil => rfl
  | cons i xs ih =>
    obtain ⟨args,fresh,tail⟩ := ok.split
    have prior : ∀ v x, c v = some x → add s i.op x :=
      fun v x hit => .inl (available v x hit)
    rw [scan] at mem
    have later := fun a => ih tail (c := (visit c i).1) a (fun _ m => mem (List.mem_cons_of_mem _ m))
    have first := mem List.mem_cons_self
    rw [show ops c (i::xs) = Branch.lower (visit c i).2 :: ops (visit c i).1 xs from rfl,
      List.map_cons]
    unfold visit at first later ⊢
    split
    · rename_i miss
      rw [miss] at later
      simp only [row,List.map_cons,List.filter_cons,Branch.lower] at later ⊢
      rw [later prior]
    · rename_i d v hit
      have eq := recognized hit
      subst i
      split
      · rename_i x found
        have different : d ≠ x := by
          intro eq
          subst x
          exact fresh _ rfl (available _ _ found)
        simp only [literal,found] at first later
        have edge : links p d = some x := by
          unfold links
          rw [Copies.lookup .x86 full (legal h) first (d := d) rfl]
          simp [Copies.candidate,Projected.Dedup.dedup_pair,different]
        have rest := later prior
        change row p (.defn d false [] _ :: _) = row p (.defn d false [x] _ :: _)
        simp only [row,List.map_cons,List.filter_cons,Flow.rename,retain,edge,
          Option.isNone_some,Bool.false_eq_true,↓reduceIte] at rest ⊢
        exact rest
      · rename_i miss
        simp only [literal,miss] at later
        have next : ∀ w x, (if w = v then some d else c w) = some x →
            add s (Arithmetic.Inst.op (E := E) (.calc d (.literal v))) x := by
          intro w x found
          split at found
          · cases found; exact .inr rfl
          · exact prior w x found
        have rest := later next
        simp only [row,List.map_cons,List.filter_cons,Branch.lower] at rest ⊢
        rw [rest]

theorem original (h : SSA g (Arithmetic.source p)) :
    (Arithmetic.source p).map (row p) = propagate (links p) (renameTo p) (moves p) := by
  rw [Arithmetic.source_eq]
  simp only [propagate,Flow.sweep,renamed,moves,Branch.source,staged,List.map_map,Function.comp_def]
  apply List.map_congr_left
  intro xs m
  obtain ⟨n,hn,eq⟩ := List.getElem_of_mem m
  have bx : Arithmetic.body p n = xs := by
    rw [Arithmetic.body,List.getElem?_eq_getElem hn,eq]; rfl
  have ok := Arithmetic.Cse.scope_at h n
  rw [bx] at ok
  rw [drop_moves h ok (c := empty) (by simp [empty])
    (fun _ mx => List.mem_flatten.mpr ⟨_,List.mem_map_of_mem m,mx⟩)]
  simp only [row,ops,List.map_map,Function.comp_def]

#print axioms proof
#print axioms drop_moves
#print axioms original
end Optimizer.Mir.Native.Dedup

namespace Optimizer.Mir.Native.Dedup
open MirDce Named
open Flow (Scope SSA)
variable {E : Type} {xs : Input E} {ins : Scope}

abbrev input (xs : Input E) := Typed.lower (lower xs)

def run (xs : Input E) := prune (renameTo (input xs)) (live (input xs)) xs

theorem program_eq (h : Valid xs ins) :
    program (Edit.graph (live (input xs)) (renameTo (input xs)) (graph xs)) =
    Flow.propagate (links (input xs)) (renameTo (input xs)) (moves (input xs)) := by
  rw [Edit.program_eq,← Typed.lower_eq,← original (Typed.valid h).ssa]
  have keep : (Edit.keep (live (input xs)) : Op (Frame E) → _) =
      Flow.retain (links (input xs)) := by funext i; cases i <;> rfl
  unfold Edit.row row
  rw [keep]

theorem routes (h : Valid xs ins) :
    Edit.Routes (live (input xs)) (renameTo (input xs)) (graph xs) ins := by
  intro n y _ _ x _ outgoing
  have ok := (Typed.valid h).ssa
  rw [program_eq h]
  apply Flow.linked_outgoing (legal ok) (proof ok).toTracks (via ok)
  rw [← Typed.lower_eq] at outgoing
  have eq := (change (input xs)).same
  simp only [Flow.outgoing,eq.incoming_eq,eq.exit_eq]
  exact outgoing

/-- All blocks are scanned before redirecting uses, so a phi source
    can be changed even if the defining block appears later. -/
theorem all_inputs (h : Valid xs ins) : Valid (run xs) ins ∧ Equivalent xs (run xs) := by
  have ready := Typed.valid h
  have ok := legal ready.ssa
  have proved := proof ready.ssa
  have direct := via ready.ssa
  have shape := Edit.shape (live (input xs)) (renameTo (input xs)) (graph xs)
  change Legal (graph (run xs)) ins ∧ ∀ e r,
    Sir.Trace.observe (Named.run (graph (run xs))) (start (graph (run xs)) e r) =
    Sir.Trace.observe (Named.run (graph xs)) (start (graph xs) e r)
  rw [run,graph_eq]
  refine ⟨Edit.legal _ _ h ?_ (routes h), shape.all_inputs ?_⟩
  · rw [program_eq h]
    exact Flow.ssa ok proved.toTracks direct
  · intro e r n
    have ctrl := ((change (input xs)).routes ready.ctrl).realizes
    rw [program_eq h,← Typed.lower_eq,← same ready.ssa]
    exact Flow.sound ok ctrl proved direct (start_entry _ _ e r) r n

#print axioms program_eq
#print axioms routes
#print axioms all_inputs
end Optimizer.Mir.Native.Dedup

namespace Optimizer.Mir.Native.Dedup.Cases
open MirDce Named

def load (d : Reg) : Inst Unit := .scalar (.calc d (.literal 0xffffffffffffffff))

def sample : Input Unit :=
  [⟨7,[],[],.jump 31⟩,
   ⟨11,[⟨8,[(31,3)]⟩],[load 9,load 12],.ret 0⟩,
   ⟨31,[],[load 1,load 2,load 3,.scalar (.calc 4 (.binary (.wide .xor) 2 3))],
     .branch (.reg 3) 11 11⟩]

def results (xs : Input Unit) :=
  (xs.flatMap Block.body).filterMap fun i => match i with
    | .scalar (.calc d e) => some (d,e)
    | _ => none

def transfers (xs : Input Unit) :=
  xs.flatMap fun b => b.phis.flatMap (fun y => y.sources.map Prod.snd) ++
    match b.exit with
    | .branch (.reg x) .. => [x]
    | _ => []

set_option maxRecDepth 4000

theorem local_only :
    results (run sample) =
      [(9,.literal 0xffffffffffffffff),(1,.literal 0xffffffffffffffff),
       (4,.binary (.wide .xor) 1 1)] := by decide +kernel

theorem later_source : transfers (run sample) = [1,1] := by decide +kernel

#print axioms local_only
#print axioms later_source
end Optimizer.Mir.Native.Dedup.Cases
