import SirBuilder
import SirGuardedTransfer

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}

/-- Regioned addresses are disjoint in the SIR memory. A sparse object
    denotes its stable snapshot overlaid with the writes staged so far. -/
structure Layout where
  sparse : Nat → Bool
  stable : Nat → Bool
  shadow : Nat → Nat
  width : Nat → Nat
  privateSlot : ∀ a, stable (shadow a) = false

structure Marker where
  src : Nat
  dst : Nat
  offset : Nat
  bits : Nat
  triggers : List Trigger
  deriving DecidableEq

def Marker.emit (p : Marker) : Instruction w := .commit p.src p.dst p.offset p.bits p.triggers

/-- A sparse publication names the same object in both regions. It
    covers the complete object, has no trigger and reads no register. -/
structure Full (l : Layout) (p : Marker) : Prop where
  output : l.stable p.dst
  input : p.src = l.shadow p.dst
  zero : p.offset = 0
  entire : p.bits = l.width p.dst
  quiet : p.triggers = []

def Legal (l : Layout) (ps : List Marker) := ∀ p ∈ ps, Full l p

def marked (ps : List Marker) (a : Nat) := ps.any (fun p => p.dst == a)

/-- The reference looks up the complete result in the final working
    image once per object. It does not traverse the markers in order. -/
def publish (l : Layout) (write : Nat → Bool) (m : Memory) : Memory :=
  fun a i => if write a ∧ i < l.width a then m (l.shadow a) i else m a i

def install (p : Marker) (m : Memory) : Memory :=
  store m p.dst p.offset p.bits (fun i => m p.src (p.offset + i))

variable {l : Layout} {p : Marker} {ps qs : List Marker} {a : Nat}

theorem independent (h : Full l p) (m : Memory) (a : Nat) :
    install p m (l.shadow a) = m (l.shadow a) := by
  have ne : l.shadow a ≠ p.dst := by
    intro eq
    have bad := h.output
    rw [← eq,l.privateSlot] at bad
    contradiction
  funext i
  simp [install,store,ne]

theorem install_first (h : Full l p) (m : Memory) (ps : List Marker) :
    publish l (marked ps) (install p m) = publish l (marked (p::ps)) m := by
  funext a i
  by_cases written : marked ps a ∧ i < l.width a
  · have also : marked (p::ps) a = true := by
      unfold marked
      rw [List.any_cons,show ps.any (fun p => p.dst == a) = true from written.1,Bool.or_true]
    simp only [publish,if_pos written,if_pos (And.intro also written.2),independent h]
  rw [publish,if_neg written,publish]
  simp only [marked,List.any_cons,Bool.or_eq_true,beq_iff_eq,
    install,store,h.zero,h.input,h.entire,Nat.zero_add,Nat.sub_zero]
  unfold marked at written
  by_cases same : p.dst = a
  · subst a
    simp
  simp only [same,Ne.symm same,false_and,false_or,if_false,if_neg written]

theorem no_writes (l : Layout) (m : Memory) : publish l (marked []) m = m := by
  funext a i
  simp [publish,marked]

theorem complete (h : Legal l ps) (m : Memory) :
    ps.foldl (fun t p => install p t) m = publish l (marked ps) m := by
  induction ps generalizing m with
  | nil => exact (no_writes l m).symm
  | cons p rest ih =>
    rw [List.foldl_cons,ih (fun q mem => h q (List.mem_cons_of_mem p mem)),
      install_first (h p List.mem_cons_self)]

theorem reorder (hs : Legal l ps) (ht : Legal l qs)
    (cover : ∀ d, (∃ p ∈ ps, p.dst = d) ↔ ∃ p ∈ qs, p.dst = d) (m : Memory) :
    ps.foldl (fun t p => install p t) m = qs.foldl (fun t p => install p t) m := by
  have eq : marked ps = marked qs := by
    funext a
    exact Bool.eq_iff_iff.mpr (by simpa [marked,List.any_eq_true] using cover a)
  rw [complete hs,complete ht,eq]

theorem posted (h : Legal l ps) (four : Bool) (sg : Nat → Bool) (s : Frame w) :
    body four sg (ps.map Marker.emit) s = ([],{s with world := publish l (marked ps) s.world},none) := by
  induction ps generalizing s with
  | nil => simp [body,no_writes]
  | cons p rest ih =>
    have one := h p List.mem_cons_self
    have emitted : execute four sg p.emit s = ([],{s with world := install p s.world},none) := by
      simp only [Marker.emit,execute,one.quiet,install]
      rfl
    simp only [List.map_cons,body,emitted,ih (fun q mem => h q (List.mem_cons_of_mem p mem)),
      List.nil_append,install_first one]
#print axioms independent
#print axioms install_first
#print axioms no_writes
#print axioms complete
#print axioms reorder
#print axioms posted
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {l : Layout} {p : Marker} {ps qs : List Marker} {a i : Nat}

/-- IEEE 1800-2023 §§4.6, 4.9.4 and 10.4.2. The evaluator captures
    the indexed target as well as the RHS. A frozen update retains both
    four-state planes. It may overlap any number of previous updates. -/
structure Write where
  dst : Nat
  off : Nat
  bits : Nat
  value : Nat → Cell

abbrev Batch := List (Memory → Write)

def sample (m : Memory) (batch : Batch) := batch.map (fun capture => capture m)

def apply (m : Memory) (w : Write) := store m w.dst w.off w.bits w.value

def stage (l : Layout) (m : Memory) (w : Write) :=
  store m (l.shadow w.dst) w.off w.bits w.value

def Same (l : Layout) (m n : Memory) := ∀ a, l.stable a → m a = n a

def Separate (l : Layout) :=
  ∀ a b, l.stable a → l.stable b → l.shadow a = l.shadow b → a = b

def Seeded (l : Layout) (ps : List Marker) (m : Memory) :=
  ∀ a, l.stable a → marked ps a → ∀ i, i < l.width a → m (l.shadow a) i = m a i

structure Covered (l : Layout) (ps : List Marker) (w : Write) : Prop where
  stable : l.stable w.dst
  listed : marked ps w.dst
  fits : w.off + w.bits ≤ l.width w.dst

variable {m n : Memory} {v : Write} {ws : List Write}

theorem stable_read (l : Layout) (m : Memory) (ws : List Write) :
    Same l (ws.foldl (stage l) m) m := by
  induction ws generalizing m with
  | nil => exact fun _ _ => rfl
  | cons v rest ih =>
    intro a stable
    have ne : a ≠ l.shadow v.dst := by
      rintro rfl
      rw [l.privateSlot] at stable
      contradiction
    rw [List.foldl_cons,ih _ a stable]
    funext i
    simp [stage,store,ne]

theorem first_image (ok : Seeded l ps m) : Same l (publish l (marked ps) m) m := by
  intro a h
  funext i
  unfold publish
  split
  · rename_i marked
    exact ok a h marked.1 i marked.2
  · rfl

theorem after_write (unique : Separate l) (ok : Covered l ps v)
    (rel : Same l (publish l (marked ps) m) n) :
    Same l (publish l (marked ps) (stage l m v)) (apply n v) := by
  intro a stable
  funext i
  have atBit := congrFun (rel a stable) i
  have ne : a ≠ l.shadow v.dst := by
    intro eq
    rw [eq,l.privateSlot] at stable
    contradiction
  by_cases id : a = v.dst
  · subst a
    have fits := ok.fits
    simp only [apply,stage,publish,store,ne,ok.listed,true_and,false_and,if_false] at atBit ⊢
    by_cases inside : v.off ≤ i ∧ i < v.off + v.bits
    · simp only [if_pos inside,if_pos (show i < l.width v.dst by omega)]
    simp only [if_neg inside]
    exact atBit
  · have apart : l.shadow a ≠ l.shadow v.dst := fun eq => id (unique _ _ stable ok.stable eq)
    simpa only [apply,stage,publish,store,ne,id,apart,false_and,if_false] using atBit

theorem all_writes (unique : Separate l) (ok : ∀ v ∈ ws, Covered l ps v)
    (rel : Same l (publish l (marked ps) m) n) :
    Same l (publish l (marked ps) (ws.foldl (stage l) m)) (ws.foldl apply n) := by
  induction ws generalizing m n with
  | nil => exact rel
  | cons v rest ih =>
    exact ih (fun x h => ok x (List.mem_cons_of_mem _ h))
      (after_write unique (ok v List.mem_cons_self) rel)

theorem nba (legal : Legal l ps) (unique : Separate l) (seed : Seeded l ps m)
    (batch : Batch) (ok : ∀ v ∈ sample m batch, Covered l ps v) :
    let writes := sample m batch
    let pending := writes.foldl (stage l) m
    Same l pending m ∧
      Same l (ps.foldl (fun t p => install p t) pending) (writes.foldl apply m) := by
  dsimp only
  rw [complete legal]
  exact ⟨stable_read _ _ _,all_writes unique ok (first_image seed)⟩
#print axioms stable_read
#print axioms first_image
#print axioms after_write
#print axioms all_writes
#print axioms nba
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {l : Layout} {p : Marker} {ps qs : List Marker} {a i : Nat}

variable {ws : List Write}

/-- A bit-level abstraction of dirty storage. Clean backing bytes may
    be arbitrary. A coarser dirty granule must preserve its other bits
    when it first becomes dirty. -/
structure Buffer where
  data : Memory
  dirty : Nat → Nat → Bool

def clear (backing : Memory) : Buffer := ⟨backing,fun _ _ => false⟩

def overlay (base : Memory) (b : Buffer) : Memory :=
  fun a i => if b.dirty a i then b.data a i else base a i

def deposit (b : Buffer) (v : Write) : Buffer :=
  ⟨apply b.data v,fun a i =>
    if a = v.dst ∧ v.off ≤ i ∧ i < v.off + v.bits then true else b.dirty a i⟩

theorem deposited (base : Memory) (b : Buffer) (v : Write) :
    overlay base (deposit b v) = apply (overlay base b) v := by
  funext a i
  simp only [overlay,deposit,apply,store]
  split <;> rfl

theorem accumulated (base : Memory) (b : Buffer) (ws : List Write) :
    overlay base (ws.foldl deposit b) = ws.foldl apply (overlay base b) := by
  induction ws generalizing b with
  | nil => rfl
  | cons v vs ih => rw [List.foldl_cons,ih,deposited,List.foldl_cons]

/-- Only the sparse objects need a reverse address lookup. -/
structure Addressing (l : Layout) where
  owner : Nat → Nat
  reverse : ∀ a, l.stable a → owner (l.shadow a) = a

def image (addr : Addressing l) (base : Memory) (b : Buffer) : Memory :=
  fun a => if l.stable a then base a else
    if l.shadow (addr.owner a) = a then overlay base b (addr.owner a) else base a

theorem shadow_read (addr : Addressing l) (base : Memory) (b : Buffer) (h : l.stable a) :
    image addr base b (l.shadow a) = overlay base b a := by
  simp [image,l.privateSlot,addr.reverse _ h]

theorem included (ok : ∀ v ∈ ws, Covered l ps v) (base : Memory)
    (out : ¬(marked ps a ∧ i < l.width a)) :
    ws.foldl apply base a i = base a i := by
  induction ws generalizing base with
  | nil => rfl
  | cons v vs ih =>
    rw [List.foldl_cons,ih (fun x h => ok x (List.mem_cons_of_mem _ h)),apply,store]
    split
    · rename_i hit
      have h := ok v List.mem_cons_self
      obtain ⟨rfl,_,_⟩ := hit
      have fits := h.fits
      exact (out ⟨h.listed,by omega⟩).elim
    rfl

/-- No assumption is made on the initial contents of dirty storage.
    Clearing the dirty map is enough. -/
theorem unseeded (legal : Legal l ps) (addr : Addressing l) (base backing : Memory)
    (batch : Batch) (ok : ∀ v ∈ sample base batch, Covered l ps v)
    (four : Bool) (sg : Nat → Bool) (s : Frame w) :
    let writes := sample base batch
    let input := image addr base (writes.foldl deposit (clear backing))
    let actual := body four sg (ps.map Marker.emit) {s with world := input}
    Same l input base ∧ actual.1 = [] ∧ actual.2.2 = none ∧
      Same l actual.2.1.world (writes.foldl apply base) := by
  dsimp only
  rw [posted legal]
  refine ⟨fun a stable => by simp [image,stable],rfl,rfl,?_⟩
  intro a stable
  have init : overlay base (clear backing) = base := by
    funext a i
    simp [overlay,clear]
  funext i
  simp only [publish,shadow_read addr _ _ stable,accumulated,init]
  split
  · rfl
  · rename_i outside
    rw [included ok base outside]
    simp [image,stable]
#print axioms deposited
#print axioms accumulated
#print axioms shadow_read
#print axioms included
#print axioms unseeded
end Optimizer.Sir.Execution.Sparse
