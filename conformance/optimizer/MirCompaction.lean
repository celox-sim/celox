import MirAliasesFlow
import MirRenumber
import MirSink

/- VReg compaction is independent of dominance and of block order.
   Phi sources read the original snapshot. The file agreement covers
   all executable references, including external inputs and unreachable
   blocks. The world component contains the complete control state. -/
namespace Optimizer.Mir.Compact
open MirDce Uses

variable {E : Type} {p : MirDce.Program E} {xs : List Reg} {r q a b : File}

def refs (p : MirDce.Program E) :=
  p.flatten.flatMap (fun i => (destination i).toList ++ reads i)

def change (f : Names) : Op E → Op E
  | .defn d true args eval => .defn (f d) true (args.map f) eval
  | .defn d false args eval => .defn (f d) false (replaceUses f args) eval
  | .effect d args eval => .effect (d.map f) (replaceUses f args) eval

def rename (f : Names) (p : MirDce.Program E) := p.map (List.map (change f))
def compact (p : MirDce.Program E) := rename (name (refs p)) p

def Covers (xs : List Reg) (i : Op E) :=
  (∀ d, destination i = some d → d ∈ xs) ∧ reads i ⊆ xs

theorem covered {i : Op E} (h : i ∈ p.flatten) : Covers (refs p) i := by
  constructor
  · intro d hd
    exact List.mem_flatMap.mpr ⟨i, h, List.mem_append.mpr (.inl (by simp [hd]))⟩
  · intro d hd
    exact List.mem_flatMap.mpr ⟨i, h, List.mem_append.mpr (.inr hd)⟩

theorem Match.write (agree : Match xs r q) {d : Option Reg} (m : ∀ y, d = some y → y ∈ xs)
    (v : Word) : Match xs (write r d v) (write q (d.map (name xs)) v) := by
  intro x hx
  cases d with
  | none => exact agree _ hx
  | some y =>
    by_cases eq : x = y
    · simp [MirDce.write, eq]
    · have ne : name xs x ≠ name xs y := fun he => eq (one_to_one hx (m y rfl) he)
      simp [MirDce.write, ne, eq, agree _ hx]

theorem Match.read (h : Match xs r q) {args : List Reg} (sub : args ⊆ xs) :
    (args.map (name xs)).map q = args.map r := by
  rw [List.map_map]
  exact List.map_congr_left (fun _ m => (h _ (sub m)).symm)

theorem run_block {ops : List (Op E)} (ok : ∀ i ∈ ops, Covers xs i) (hs : Match xs a b)
    (e : E) (h : Match xs r q) :
    let pre := exec a ops (e, r)
    let post := exec b (ops.map (change (name xs))) (e, q)
    pre.1 = post.1 ∧ Match xs pre.2 post.2 := by
  induction ops generalizing e r q with
  | nil => exact ⟨rfl, h⟩
  | cons i ops ih =>
    obtain ⟨dest, src⟩ := ok i List.mem_cons_self
    have rest {r q : File} := ih (r := r) (q := q) (fun j m => ok j (List.mem_cons_of_mem _ m))
    cases i with
    | effect d args act =>
      simp only [List.map_cons, change, simultaneous (contracting xs args), exec,
        h.read (args := args) src]
      exact rest _ (h.write dest _)
    | defn d prev args eval =>
      cases prev
      · simp only [List.map_cons, change, simultaneous (contracting xs args), exec,
          Bool.false_eq_true, ↓reduceIte, h.read (args := args) src]
        exact rest _ (h.write dest _)
      · simp only [List.map_cons, change, exec, ↓reduceIte, hs.read (args := args) src]
        exact rest _ (h.write dest _)

theorem block_eq (p : MirDce.Program E) (f : Names) (i : Nat) :
    Flow.block (rename f p) i = (Flow.block p i).map (change f) := by
  simp only [Flow.block, rename, List.getElem?_map]
  cases p[i]? <;> rfl

theorem all_traces (pc : E → Nat) (n : Nat) (e : E) (h : Match (refs p) r q) :
    trace pc (compact p) n (e,q) = trace pc p n (e,r) := by
  induction n generalizing e q r with
  | zero => rfl
  | succ n ih =>
    have ok (i) (m : i ∈ Flow.block p (pc e)) : Covers (refs p) i := by
      by_cases valid : pc e < p.length
      · exact covered (List.mem_flatten.mpr ⟨_, Flow.block_mem valid, m⟩)
      · simp [Flow.block, List.getElem?_eq_none (Nat.le_of_not_lt valid)] at m
    obtain ⟨eq, hr⟩ := run_block ok h e h
    have step {s t : State E} (he : s.1 = t.1) (match' : Match (refs p) s.2 t.2) :
        t.1 :: trace pc (compact p) n t = s.1 :: trace pc p n s := by
      rcases s with ⟨v,r'⟩; rcases t with ⟨w,q'⟩
      change v = w at he; subst w
      exact congrArg (List.cons _) (ih _ match')
    have atPC : (compact p)[pc e]?.getD [] = (Flow.block p (pc e)).map (change (name (refs p))) :=
      block_eq p _ _
    simp only [trace, atPC]
    exact step eq hr

theorem all_inputs (pc : E → Nat) (p : MirDce.Program E) (n : Nat) (e : E) (r : File) :
    trace pc (compact p) n (e, pack (refs p) r) = trace pc p n (e,r) :=
  all_traces pc n e (initial _ _)

#print axioms run_block
#print axioms all_traces
#print axioms all_inputs
end Optimizer.Mir.Compact

/- Spill metadata is not a root of liveness. Payloads such as reload
   costs, offsets and widths are transported without inspection. -/
namespace Optimizer.Mir.Compact
open MirDce

structure Descriptor (A B : Type) where
  payload : A
  insert : Option (Reg × B)
  deriving DecidableEq

variable {A B : Type} {ds : List (Descriptor A B)} {xs : List Reg} {n i k : Nat}

/-- The index of the old executable operand must still be allocated
    when the pass reads a descriptor, even for dead provenance. -/
def Allocated (ds : List (Descriptor A B)) :=
  ∀ d ∈ ds, ∀ x b, d.insert = some (x,b) → x.toNat < ds.length

def Descriptor.rewrite (t : Table) (d : Descriptor A B) : Descriptor A B :=
  { d with insert := d.insert.bind fun (x,b) =>
    let v := t.slot x.toNat
    if Projected.compactDrop v then none else some (v,b) }

def Descriptor.spec (xs : List Reg) (d : Descriptor A B) : Descriptor A B :=
  { d with insert := d.insert.bind fun (x,b) =>
    if x ∈ xs then some (name xs x,b) else none }

theorem descriptor_ok (lim : n < 2^32) (hi : InRange xs n) (d : Descriptor A B) :
    d.rewrite (build (marks xs) n) = d.spec xs := by
  rw [Descriptor.rewrite, Descriptor.spec]
  cases d.insert with
  | none => rfl
  | some v =>
    rcases v with ⟨x,b⟩
    simp only [Option.bind, absent_iff lim hi]
    by_cases m : x ∈ xs
    · simp [m, table_on hi m]
    · simp [m]

theorem skipped_live {u : Marks} (skip : Projected.compactSkip (rank u n) n = true)
    (lt : i < n) : u i = true := by
  have eq := skip_id skip lt
  rw [Projected.compact_skip, beq_iff_eq] at skip
  have le := (bounds u lt).2
  rw [next] at le
  split at le
  · assumption
  · omega

theorem skipped_desc (hi : InRange xs ds.length)
    (skip : Projected.compactSkip (rank (marks xs) ds.length) ds.length = true)
    (allocated : Allocated ds) {d : Descriptor A B} (m : d ∈ ds) : d = d.spec xs := by
  rw [Descriptor.spec]
  cases eq : d.insert with
  | none => simp only [Option.bind]; rw [← eq]
  | some v =>
    rcases v with ⟨x,b⟩
    have live := (hits _ _).mp (skipped_live skip (allocated _ m _ _ eq))
    simp only [Option.bind, if_pos live, same_name hi skip live]
    rw [← eq]

def collect (xs : List Reg) (ds : List (Descriptor A B)) : Nat → List (Descriptor A B)
  | 0 => []
  | i+1 =>
    let prev := collect xs ds i
    if marks xs i then
      let new := ds[i]?.map (Descriptor.rewrite (build (marks xs) ds.length))
      prev ++ new.toList
    else prev

theorem size (xs : List Reg) (bound : k ≤ ds.length) :
    (collect xs ds k).length = rank (marks xs) k := by
  induction k with
  | zero => rfl
  | succ k ih =>
    have lt : k < ds.length := bound
    rw [collect, next, List.getElem?_eq_getElem lt]
    cases marks xs k <;> simp [ih (Nat.le_of_lt lt)]

theorem at_rank (lim : ds.length < 2^32) (hi : InRange xs ds.length)
    (hit : marks xs i = true) (lt : i < k) (bound : k ≤ ds.length) :
    (collect xs ds k)[rank (marks xs) i]? = ds[i]?.map (Descriptor.spec xs) := by
  induction k with
  | zero => omega
  | succ k ih =>
    have last : k < ds.length := bound
    have le := Nat.le_of_lt last
    rw [collect]
    by_cases eq : i = k
    · subst i
      simp only [hit, ↓reduceIte, List.getElem?_eq_getElem last, Option.map_some, Option.toList_some]
      rw [← size xs le, List.getElem?_concat_length, descriptor_ok lim hi]
    · have prior : i < k := by omega
      have enough : rank (marks xs) i < (collect xs ds k).length := by
        rw [size xs le]; exact strict hit prior
      split
      · rw [List.getElem?_append_left enough]; exact ih prior le
      · exact ih prior le

def spills (xs : List Reg) (ds : List (Descriptor A B)) :=
  if Projected.compactSkip (rank (marks xs) ds.length) ds.length then ds
  else collect xs ds ds.length

theorem spills_size (xs : List Reg) (ds : List (Descriptor A B)) :
    (spills xs ds).length = rank (marks xs) ds.length := by
  simp only [spills, Projected.compact_skip, beq_iff_eq]
  split
  · exact Eq.symm ‹_›
  · exact size xs (Nat.le_refl _)

theorem spill_location (lim : ds.length < 2^32) (hi : InRange xs ds.length)
    (allocated : Allocated ds) {x : Reg} (hit : x ∈ xs) :
    (spills xs ds)[(name xs x).toNat]? = ds[x.toNat]?.map (Descriptor.spec xs) := by
  rw [spills]
  split
  next skip =>
    rw [same_name hi skip hit, List.getElem?_eq_getElem (hi _ hit), Option.map_some]
    exact congrArg some (skipped_desc hi skip allocated (List.getElem_mem _))
  next =>
    rw [value]
    exact at_rank lim hi ((hits _ _).mpr hit) (hi _ hit) (Nat.le_refl _)

#print axioms descriptor_ok
#print axioms skipped_desc
#print axioms at_rank
#print axioms spills_size
#print axioms spill_location
end Optimizer.Mir.Compact

namespace Optimizer.Mir.Compact
open MirDce Uses
variable {E A B : Type} {p : MirDce.Program E} {n : Nat}

theorem change_on {f : Names} {i : Op E} (hi : i ∈ p.flatten)
    (same : ∀ x ∈ refs p, f x = name (refs p) x) :
    change f i = change (name (refs p)) i := by
  obtain ⟨d, r⟩ := covered hi
  have equal : (reads i).map f = (reads i).map (name (refs p)) :=
    List.map_congr_left (fun x m => same _ (r m))
  have shrink : Contracts (reads i) f := by
    intro x m
    rw [same _ (r m)]; exact contracting _ _ x m
  have dst : (destination i).map f = (destination i).map (name (refs p)) := by
    cases eq : destination i with
    | none => rfl
    | some x => simp [same _ (d _ eq)]
  cases i with
  | defn x entry args eval =>
    cases entry <;>
      simp only [reads, destination] at equal shrink d <;>
      simp only [change, same _ (d x rfl), simultaneous shrink, simultaneous (contracting _ _), equal]
  | effect x args act =>
    simp only [reads, destination] at equal shrink dst
    rw [change, change, simultaneous shrink, simultaneous (contracting _ _), dst, equal]

theorem rename_on {f : Names} (same : ∀ x ∈ refs p, f x = name (refs p) x) :
    rename f p = compact p := by
  apply List.map_congr_left
  intro b hb
  exact List.map_congr_left fun i m => change_on (List.mem_flatten.mpr ⟨b, hb, m⟩) same

theorem rename_id (p : MirDce.Program E) : rename id p = p := by
  have eq : (change id : Op E → _) = id := by
    funext i
    have shrink (ys) : Contracts ys id := fun _ _ => Nat.le_refl _
    cases i with
    | defn d prev args eval => cases prev <;> simp [change, simultaneous (shrink args)]
    | effect => simp [change, simultaneous (shrink _)]
  simp [rename, eq]

theorem packed_refs (p : MirDce.Program E) : refs (compact p) = (refs p).map (name (refs p)) := by
  simp only [compact, rename, refs, ← List.map_flatten, List.flatMap_map, List.map_flatMap]
  apply congrArg (fun f => p.flatten.flatMap f)
  funext i
  cases i with
  | defn x entry args eval =>
    cases entry <;> simp [change, reads, destination, simultaneous (contracting _ _)]
  | effect =>
    simp [change, reads, destination, simultaneous (contracting _ _), Option.toList_map]

def run (p : MirDce.Program E) (n : Nat) :=
  let t := build (marks (refs p)) n
  if Projected.compactSkip t.count n then p
  else rename (fun x => t.slot x.toNat) p

theorem run_eq (hi : InRange (refs p) n) : run p n = compact p := by
  rw [run]
  split
  next skip => exact (rename_id p).symm.trans (rename_on (fun _ h => (same_name hi skip h).symm))
  next => exact rename_on (fun _ h => table_on hi h)

theorem full (hi : InRange (refs p) n) (k : Reg) :
    k ∈ refs (run p n) ↔ k.toNat < rank (marks (refs p)) n := by
  rw [run_eq hi, packed_refs, List.mem_map]
  constructor
  · rintro ⟨x, hit, rfl⟩
    exact in_bounds hi hit
  · intro lt
    obtain ⟨x, m, eq⟩ := onto _ lt
    exact ⟨x, m, BitVec.eq_of_toNat_eq eq⟩

structure Valid (p : MirDce.Program E) (ds : List (Descriptor A B)) : Prop where
  lim : ds.length < 2^32
  hi : InRange (refs p) ds.length
  allocated : Allocated ds

theorem Valid.safe {ds : List (Descriptor A B)} (h : Valid p ds) :
    let q := run p ds.length
    let result := spills (refs p) ds
    (result.length ≤ ds.length ∧ ∀ k, k ∈ refs q ↔ k.toNat < result.length) ∧
    (∀ x ∈ refs p, name (refs p) x ≠ missing ∧
      result[(name (refs p) x).toNat]? = ds[x.toNat]?.map (Descriptor.spec (refs p))) ∧
    ∀ pc n e r, trace pc q n (e, pack (refs p) r) = trace pc p n (e,r) := by
  refine ⟨⟨?_, fun k => ?_⟩, fun x m => ⟨not_missing h.lim h.hi m,
    spill_location h.lim h.hi h.allocated m⟩, ?_⟩
  · rw [spills_size]; exact small _ _
  · rw [spills_size]; exact full h.hi k
  · rw [run_eq h.hi]; exact fun pc => all_inputs pc p

#print axioms rename_on
#print axioms packed_refs
#print axioms run_eq
#print axioms full
#print axioms Valid.safe
end Optimizer.Mir.Compact

namespace Optimizer.Mir.Compact
open MirDce
variable {E A B : Type} {p : MirDce.Program E} {ds : List (Descriptor A B)}

theorem Valid.preserved (h : Valid p ds) : Valid (run p ds.length) (spills (refs p) ds) := by
  obtain ⟨⟨le, every⟩, atName, _⟩ := h.safe
  have bound := Nat.lt_of_le_of_lt le h.lim
  refine ⟨bound, fun k m => (every k).mp m, ?_⟩
  intro d m y b hy
  obtain ⟨k, hk⟩ := List.mem_iff_getElem?.mp m
  have lt := (List.getElem?_eq_some_iff.mp hk).choose
  rw [spills_size] at lt
  obtain ⟨x, hit, loc⟩ := onto _ lt
  rw [← loc, (atName _ hit).2] at hk
  obtain ⟨d', _, rfl⟩ := Option.map_eq_some_iff.mp hk
  simp only [Descriptor.spec] at hy
  cases eq : d'.insert with
  | none => simp [eq] at hy
  | some v =>
    rcases v with ⟨z,c⟩
    simp only [eq, Option.bind] at hy
    split at hy
    next live =>
      obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj hy)
      rw [spills_size]
      exact in_bounds h.hi live
    next => contradiction

theorem Valid.fixed (h : Valid p ds) :
    let q := run p ds.length
    let result := spills (refs p) ds
    run q result.length = q ∧ spills (refs q) result = result := by
  let q := run p ds.length
  let result := spills (refs p) ds
  have count (k) (le : k ≤ result.length) : rank (marks (refs q)) k = k := by
    induction k with
    | zero => rfl
    | succ k ih =>
      have lt : k < result.length := le
      have eq : (BitVec.ofNat 32 k).toNat = k :=
        Nat.mod_eq_of_lt (Nat.lt_trans lt h.preserved.lim)
      have live := (hits (refs q) (BitVec.ofNat 32 k)).mpr
        ((h.safe.1.2 _).mpr (eq.symm ▸ lt))
      rw [eq] at live
      rw [next, if_pos live, ih (Nat.le_of_lt lt)]
  have skip : Projected.compactSkip (rank (marks (refs q)) result.length) result.length = true :=
    by rw [Projected.compact_skip, beq_iff_eq]; exact count _ (Nat.le_refl _)
  exact ⟨if_pos skip, if_pos skip⟩

#print axioms Valid.preserved
#print axioms Valid.fixed
end Optimizer.Mir.Compact

namespace Optimizer.Mir.Named.Typed
open MirDce Sir.Trace Compact
variable {E : Type} {p : Input E} {ins : Flow.Scope}

/-- Named SSA to dense VRegs. External machine inputs follow their
    renaming. The usual all-zero incoming file is unchanged. -/
theorem packed_pipeline (ok : Legal (graph p) ins) (n : Nat)
    (arithmetic : List (Arithmetic.Phase .x86)) (rounds : Nat)
    (passes : List (Optimization.Phase .x86)) (e : E) (r : File) :
    let q := repeatCfg n p
    let out := Branch.source (optimize q arithmetic rounds passes)
    observe (machine (labels (graph q)) (compact out)) (start (graph q) e (pack (refs out) r)) =
      observe (Named.run (graph p)) (start (graph p) e r) := by
  refine Eq.trans ?_ ((pipeline ok n arithmetic rounds passes).2 e r)
  apply lift_trace_from
  · rfl
  intro depth
  exact Compact.all_inputs _ _ depth _ _

theorem pack_zero (xs : List Reg) : pack xs (fun _ => 0) = fun _ => 0 := by
  funext x
  rw [pack]
  split <;> rfl

#print axioms packed_pipeline
#print axioms pack_zero
end Optimizer.Mir.Named.Typed

/- Matches the VReg IDs and provenance in the Rust compaction test.
   Repetition also tests a source that is another source's new name. -/
namespace Optimizer.Mir.Compact.Cases
open MirDce

def desc (i : Nat) : Descriptor Nat Nat :=
  ⟨i, if i == 6 then some (4,8) else if i == 7 then some (5,8) else none⟩

def descs := (List.range 8).map desc

def sample : MirDce.Program Word := [
  [.defn 2 false [] (fun e _ => e), .defn 5 false [] (fun _ _ => 1), .effect none [] (fun e _ => (e,0))],
  [.defn 6 true [2] (fun _ v => v[0]?.getD 0),
   .defn 7 false [6,5] (fun _ v => v[0]?.getD 0 + v[1]?.getD 0),
   .effect none [7] (fun _ v => (v[0]?.getD 0,0))]]

theorem sample_uses :
    refs (run sample 8) = [0,1,2,0,3,2,1,3] ∧
    spills (refs sample) descs = [desc 2, desc 5, ⟨6, none⟩, ⟨7, some (1,8)⟩] := by
  have hi : InRange (refs sample) 8 := by
    simp [InRange, refs, sample, Uses.destination, reads]
  rw [run_eq hi, packed_refs]; decide +kernel

theorem overlap :
    replaceUses (name [1,2,4]) [4,2,2,1,4] = [2,1,1,0,2] ∧
    applyKeys (name [1,2,4]) [4,2,1] 4 = 0 := by
  rw [simultaneous (contracting _ _)]; decide +kernel

#print axioms sample_uses
#print axioms overlap
end Optimizer.Mir.Compact.Cases
