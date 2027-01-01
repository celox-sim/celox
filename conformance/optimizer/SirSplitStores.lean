import SirSplitChunks

namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Typed Dce Schedule Projected
variable {w : Nat → Nat} {m : Sccp.Mode}

def earlyExit : Instruction w → Bool
  | .effect .. => true
  | _ => false

def cross (m : Sccp.Mode) : Slot w → Slot w → Bool
  | _, .original .. => false
  | .original (.expr d ..), .chunk _ _ xs => xs.all fun x => d != x.src
  | x, .chunk a k xs =>
    (x.scalar m).all fun i =>
      !splitBarrier ((info i).effects && !isStore i) (earlyExit i) &&
        (stores a k xs).all (independent i)

theorem commute_chunk {x y : Slot w} (ok : cross m x y) :
    Same m (x.scalar m ++ y.scalar m) (y.scalar m ++ x.scalar m) := by
  cases y with
  | original => contradiction
  | chunk a k xs =>
    cases x with
    | original l =>
      cases l with
      | expr d e fit =>
        apply over_expr
        exact fun _ h => bne_iff_ne.mp (List.all_eq_true.mp ok _ h)
      | other i =>
        change (_ && _) = true at ok
        exact move_store (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp ok).1).2
    | chunk =>
      rw [cross] at ok <;> try simp
      exact move_many (fun _ h => move_store (Bool.and_eq_true_iff.mp h).2) ok

theorem add (m : Sccp.Mode) (xs ys : List (Slot w)) :
    scalar m (xs ++ ys) = scalar m xs ++ scalar m ys := List.flatMap_append

theorem cons_eq (m : Sccp.Mode) (x : Slot w) (xs : List (Slot w)) :
    scalar m (x::xs) = x.scalar m ++ scalar m xs := rfl

/-- Keep an issued prefix in reverse order. The plan may claim arbitrary
    positions. Stop on any unproven crossing, including a failing call. -/
def place (m : Sccp.Mode) (x : Slot w) : Nat → List (Slot w) → List (Slot w)
  | 0, ys => x :: ys
  | _+1, [] => [x]
  | n+1, y::ys =>
    if cross m y x then y :: place m x n ys else x :: y :: ys

theorem place_ok (x : Slot w) (n : Nat) (ys : List (Slot w)) :
    Same m (scalar m ys.reverse ++ x.scalar m) (scalar m (place m x n ys).reverse) := by
  induction n generalizing ys with
  | zero => simp [place,scalar,Same]
  | succ n ih =>
    cases ys with
    | nil => simp [place,scalar,Same]
    | cons y ys =>
      rw [place]
      split
      · next done =>
        have swap := ((commute_chunk done).pre (scalar m ys.reverse)).then (by
          simpa only [List.append_assoc] using (ih ys).post (y.scalar m))
        simpa [List.reverse_cons,add,show ∀ t : Slot w, scalar m [t] = t.scalar m by
          intro t; simp [scalar],List.append_assoc] using swap
      · simp [scalar,Same]

def arrange (m : Sccp.Mode) (dist : Nat → Nat) :
    Nat → List (Slot w) → List (Slot w) → List (Slot w)
  | _, rev, [] => rev.reverse
  | j, rev, x::xs => arrange m dist (j+1) (place m x (dist j) rev) xs

theorem arranged (dist : Nat → Nat) (j : Nat) (rev xs : List (Slot w)) :
    Same m (scalar m rev.reverse ++ scalar m xs) (scalar m (arrange m dist j rev xs)) := by
  induction xs generalizing j rev with
  | nil => simp [arrange,scalar,Same]
  | cons x xs ih =>
    rw [cons_eq,← List.append_assoc]
    exact ((place_ok x _ rev).post _).then (ih _ _)

#print axioms commute_chunk
#print axioms place_ok
#print axioms arranged
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Dce Projected Typed
variable {w : Nat → Nat} {live : Live} {m : Sccp.Mode} {xs : List (Lane w)}
  {s t : Frame w}

def Available (live : Live) (xs : List (Lane w)) := ∀ x ∈ xs, live x.src

theorem direct (full : Full xs) (old : Available live xs) :
    Slices (fun r => live r) xs [] (xs.map Lane.src) := by
  induction xs with
  | nil => exact .nil _
  | cons x xs ih =>
    exact .full (old _ List.mem_cons_self) (full _ List.mem_cons_self)
      (ih (fun _ h => full _ (List.mem_cons_of_mem _ h))
          (fun _ h => old _ (List.mem_cons_of_mem _ h)))

theorem match_code {xs : Code w} (m : Sccp.Mode) (same : Agree live s t)
    (cov : ∀ i ∈ xs, Covered live (info i)) :
    Match live (body m.four m.signed xs s) (body m.four m.signed xs t) := by
  obtain ⟨es,post,exit⟩ := body_sound m.four m.signed xs same cov
  obtain ⟨fs,next,stop⟩ := body_sound m.four m.signed xs
    (show Agree live t t from ⟨rfl,fun _ _ => rfl⟩) cov
  exact ⟨es.trans fs.symm,⟨post.world.trans next.world.symm,
    fun r h => (post.regs r h).trans (next.regs r h).symm⟩,exit.trans stop.symm⟩

theorem reads (old : Available live xs) (a k : Nat) :
    ∀ i ∈ stores a k xs, Covered live (info i) := by
  induction xs generalizing k with
  | nil => simp [stores]
  | cons x xs ih =>
    rw [stores,List.forall_mem_cons]
    exact ⟨⟨fun _ r h => (List.mem_singleton.mp h) ▸ old x List.mem_cons_self,
      fun h => by contradiction⟩,ih (fun _ h => old _ (List.mem_cons_of_mem _ h)) _⟩

def writeChunk (d a k : Nat) (xs : List (Lane w)) (fit : w d = total xs) : Code w :=
  [packReg d ((splitToHigh xs).map Lane.src),.store a k (total xs) d (by omega)]

theorem write_ok (m : Sccp.Mode) (h : Agree live s t) (full : Full xs)
    (old : Available live xs) (d a k : Nat) (fresh : ¬live d) (fit : w d = total xs) :
    Match live (body m.four m.signed (stores a k xs) s)
      (body m.four m.signed (writeChunk d a k xs fit) t) := by
  have p := direct (live := live) (xs := xs.reverse)
    (fun _ mem => full _ (List.mem_reverse.mp mem))
    (fun _ mem => old _ (List.mem_reverse.mp mem))
  obtain ⟨u,done,kept,eq⟩ := Coalesce.emit (four := m.four) (sg := m.signed) p old fresh fit t a k
  obtain ⟨es,after,stop⟩ := match_code m h (reads old a k)
  rw [eq] at es after stop
  rw [writeChunk,split_hi,List.nil_append] at *
  rw [done]
  exact ⟨es,⟨after.world,fun r hr => (after.regs r hr).trans (kept r hr).symm⟩,stop⟩

#print axioms direct
#print axioms match_code
#print axioms reads
#print axioms write_ok
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Dce Coalesce Typed
variable {w : Nat → Nat} {live : Live} {m : Sccp.Mode} {s t : Frame w}
  {out : Code w}

def materialize (m : Sccp.Mode) (live : Live) (d : Nat) : Slot w → Option (Code w)
  | .original l =>
    let uses := info (l.inst m)
    if !uses.readsAll && uses.uses.all live then some [l.inst m] else none
  | .chunk a k xs =>
    if xs.all (fun x => live x.src) then
      if xs.length = 1 then some (stores a k xs)
      else if !live d && xs.all (fun x => w x.src == x.bits) then
        if size : w d = total xs then some (writeChunk d a k xs size) else none
      else none
    else none

theorem materialized (h : Agree live s t) (d : Nat) (x : Slot w)
    (ok : materialize m live d x = some out) :
    Match live (body m.four m.signed (x.scalar m) s) (body m.four m.signed out t) := by
  cases x with
  | original l =>
    simp only [materialize] at ok
    split at ok
    · next hit =>
      cases ok
      simp only [Bool.and_eq_true] at hit
      apply match_code m h
      intro i mem
      obtain rfl := List.mem_singleton.mp mem
      exact ⟨fun _ => List.all_eq_true.mp hit.2,by intro yes; simp [yes] at hit⟩
    · contradiction
  | chunk a k xs =>
    rw [materialize] at ok
    split at ok
    · next ready =>
      have use : Available live xs := List.all_eq_true.mp ready
      split at ok
      · cases ok; exact match_code m h (reads use a k)
      split at ok
      · next guard =>
        split at ok
        · next size =>
          cases ok
          simp only [Bool.and_eq_true] at guard
          exact write_ok m h (fun _ mem => beq_iff_eq.mp (List.all_eq_true.mp guard.2 _ mem))
            use d a k (by intro hd; simp [hd] at guard) size
        · contradiction
      · contradiction
    · contradiction

def build (m : Sccp.Mode) (live : Live) (tmp : Nat → Nat) :
    Nat → List (Slot w) → Option (Code w)
  | _, [] => some []
  | j, x::xs => do
    let i ← materialize m live (tmp j) x
    let rest ← build m live tmp (j+1) xs
    return i ++ rest

theorem built (tmp : Nat → Nat) (j : Nat) (xs : List (Slot w)) (h : Agree live s t)
    (ok : build m live tmp j xs = some out) :
    Match live (body m.four m.signed (scalar m xs) s) (body m.four m.signed out t) := by
  induction xs generalizing j s t out with
  | nil => cases ok; exact ⟨rfl,h,rfl⟩
  | cons x xs ih =>
    obtain ⟨ys,first,rest⟩ := Option.bind_eq_some_iff.mp ok
    obtain ⟨zs,last,eq⟩ := Option.bind_eq_some_iff.mp rest
    cases eq
    obtain ⟨es,post,stop⟩ := materialized h _ _ first
    obtain ⟨fs,done,result⟩ := ih _ post last
    simp only [cons_eq,body_append,es,stop]
    cases (body m.four m.signed ys t).2.2 with
    | some => exact ⟨rfl,post,rfl⟩
    | none => exact ⟨congrArg ((body m.four m.signed ys t).1 ++ ·) fs,done,result⟩

#print axioms materialized
#print axioms built
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Dce Typed
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool}

structure Plan extends Config where
  distance : Nat → Nat → Nat
  temporary : Nat → Nat → Nat

def placements (p : Plan) (pc : Nat) (m : Sccp.Mode) (ls : List (Line w)) :=
  arrange m (p.distance pc) 0 [] (expand m p.toConfig (fun _ => none) ls)

theorem placed (p : Plan) (pc : Nat) (m : Sccp.Mode) (ls : List (Line w)) :
    Same m (ls.map (Line.inst m)) (scalar m (placements p pc m ls)) := by
  intro s
  have empty : Valid (fun _ => none) s := by intro _ _ h; contradiction
  rw [← expand_ok m p.toConfig empty ls]
  exact arranged (m := m) (p.distance pc) 0 [] _ s

def edit (p : Plan) (l : Layout u four) (pc : Nat) (b : Block u.code.width) :=
  let slots := placements p pc l.config (l.lines pc)
  (build l.config (Unused.marked u) (p.temporary pc) 0 slots).getD b.instructions

theorem edited (p : Plan) (l : Layout u four) {pc : Nat} {b : Block u.code.width}
    (hb : u.code.blocks pc = some b) {s t : Frame u.code.width}
    (h : Agree (Unused.marked u) s t) :
    Match (Unused.marked u) (body four u.code.signed b.instructions s)
      (body four u.code.signed (edit p l pc b) t) := by
  let slots := placements p pc l.config (l.lines pc)
  change Match _ (body l.config.four l.config.signed b.instructions s)
    (body l.config.four l.config.signed
      ((build l.config (Unused.marked u) (p.temporary pc) 0 slots).getD b.instructions) t)
  cases result : build l.config (Unused.marked u) (p.temporary pc) 0 slots with
  | none => exact match_code l.config h (Unused.coverage hb)
  | some ys =>
    have start := placed p pc l.config (l.lines pc) s
    rw [l.source pc b hb] at start
    rw [start]
    exact built _ _ _ h result

#print axioms placed
#print axioms edited
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Typed Process
variable {u : FiniteUnit} {four : Bool}

/-- The cleanup sweep can remove the old Concat only when no operand,
    terminator, block parameter or whole-frame reader needs it. -/
def optimize (p : Plan) (l : Layout u four) :=
  Unused.optimize (BlockRewrite.apply u (edit p l))

theorem all_inputs (p : Plan) (l : Layout u four) (h : SSA.Valid u) :
    SSA.Valid (optimize p l) ∧ Related (lower four u.code) (lower four (optimize p l).code) := by
  obtain ⟨ok,trace⟩ := BlockRewrite.result
    (show BlockRewrite.Valid u four (edit p l) from fun {_ _} hb {_ _} a => edited p l hb a) h
  exact ⟨Unused.preserves ok,trace.trans (Unused.sound _ _)⟩

def action (p : Plan) (input : Checked) (l : Layout input.val four) : Edit four input :=
  let ok := all_inputs p l input.property
  ⟨⟨optimize p l,ok.1⟩,ok.2.aligned⟩

#print axioms all_inputs
#print axioms action
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore.Examples
open Typed Dce SSA

private def w : Nat → Nat
  | 0 => 79
  | 1 => 17
  | 2 => 14
  | 3 => 41
  | 4 => 7
  | 5 => 31
  | _ => 48

private def src (fails : Bool) (bits : Nat) (fits : bits ≤ 79) : List (Line w) :=
  [.expr 0 (.concat [1,2,3,4]) trivial] ++
  (if fails then [.other (.effect none [] fun _ mem _ =>
    ⟨[],mem,some (.fatal 3),fun _ h => nomatch h⟩)] else []) ++
  [.other (.store 7 17 bits 0 fits)]

private def m : Sccp.Mode := ⟨false,fun _ => false,fun _ => false,fun _ => false⟩

private def unit (ls : List (Line w)) : FiniteUnit where
  code := ⟨w,m.signed,0,fun pc =>
    if pc = 0 then some ⟨[1,2,3,4],ls.map (Line.inst m),.ret⟩ else none⟩
  keys := [0]
  covers := by intro i b h; dsimp only at h; split at h <;> simp_all
  valid := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps k h e mem
    simp only [layout] at h
    split at h <;> simp at h
    obtain ⟨_,rfl⟩ := h
    contradiction

private def input (ls : List (Line w)) : Layout (unit ls) false where
  bit := fun _ => false
  lines := fun _ => ls
  source := by
    intro pc b h
    simp only [unit] at h
    split at h
    · cases h; rfl
    · contradiction

private def plan (limit first : Nat) : Plan where
  limit := limit
  cap := 49
  temporary := fun _ i => if i = first then 5 else 6
  distance := fun _ _ => 100

private def view {width : Nat → Nat} : Instruction width → Nat × Nat × List Nat
  | .store _ k n r _ => (k,n,[r])
  | .effect .. => (0,0,[])
  | i => (0,0,(info i).uses)

private def inspect (p : Plan) (ls : List (Line w)) :=
  (instructions (optimize p (input ls))).map view

theorem input_valid : SSA.Valid (unit (src true 79 (by decide))) :=
  check_iff.mp (by decide)

theorem packed : inspect (plan 96 0) (src false 79 (by decide)) =
    [(0,0,[1,2]),(65,31,[5]),(0,0,[3,4]),(17,48,[6])] := by decide +kernel

theorem blocked : inspect (plan 96 2) (src true 79 (by decide)) =
    [(0,0,[]),(0,0,[1,2]),(65,31,[5]),(0,0,[3,4]),(17,48,[6])] := by decide +kernel

theorem partial_write : inspect (plan 96 0) (src false 78 (by decide)) =
    [(0,0,[1,2,3,4]),(17,78,[0])] := by decide +kernel

theorem overflow : inspect (plan 95 0) (src false 79 (by decide)) =
    [(0,0,[1,2,3,4]),(17,79,[0])] := by decide +kernel

#print axioms input_valid
#print axioms packed
#print axioms blocked
#print axioms partial_write
#print axioms overflow
end Optimizer.Sir.Execution.SplitStore.Examples
