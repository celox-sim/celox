import SirArrayLoop
import SirGuardedTransfer

namespace Optimizer.Sir.Execution.ArraySearch.Plan
open Dce Count
variable {u : FiniteUnit} {n e k : Nat} (p : Plan u n e k)
  {s t z : Frame u.code.width} {x : BitVec n}

structure Ready (s t : Frame u.code.width) (x : BitVec n) : Prop where
  keep : Agree (Unused.marked u) t s
  rem : p.tmp.remaining.read t = known x

structure Loaded (s t : Frame u.code.width) (x : BitVec n) : Prop extends p.Ready s t x where
  lane : p.tmp.value.read t = known (p.src.array.lane s.world (first x))

theorem probe (h : p.Ready s t x) (ne : x ≠ 0) :
    ∃ z, body false u.code.signed (p.tmp.probe p.src) t = ([],z,none) ∧ p.Loaded s z x := by
  let idx := p.tmp.index.set t (number k (first x))
  have idxKeep : Agree (Unused.marked u) idx s :=
    touch (r := p.tmp.index) h.keep (p.hidden _ (by simp))
  let v := known (p.src.array.lane s.world (first x))
  refine ⟨p.tmp.value.set idx v,?_,⟨⟨touch (r := p.tmp.value) idxKeep
    (p.hidden _ (by simp)),?_⟩,p.tmp.value.get _ _⟩⟩
  · have capacity : x.ctz.toNat < 2^k := Nat.lt_of_lt_of_le (valid x ne) p.tmp.capacity
    simp only [Scratch.probe,Projected.ArraySearch.array_scan,body,one,h.rem,known,loaded,Dispatch.Slot.get,
      List.nil_append,number,BitVec.toNat_ofNat,Nat.mod_eq_of_lt capacity]
    have eq : idx.world = s.world := idxKeep.world
    change ([],p.tmp.value.set idx (known (p.src.array.lane idx.world (first x))),none) = _
    rw [eq]
  · rw [read_keep _ _ _ _ p.tmp.valueFree]
    exact (read_keep _ _ _ _ p.tmp.idxFree).trans h.rem

theorem equal (h : p.Loaded s t x) (a : Test u.code.width e) (mem : a ∈ p.tmp.tests) :
    ∃ z, execute false u.code.signed (unary a.2 p.tmp.value (fun v => compare v a.1)) t =
        ([],z,none) ∧ p.Loaded s z x ∧
      a.2.read z = flag (p.src.array.lane s.world (first x) == a.1) := by
  obtain ⟨valueFree,maskFree⟩ := p.tmp.independent a mem
  have tmp : ¬Unused.marked u a.2.reg :=
    p.hidden _ (List.mem_append_right _ (List.mem_map.mpr ⟨a,mem,rfl⟩))
  let b := flag (p.src.array.lane s.world (first x) == a.1)
  refine ⟨a.2.set t b,?_,⟨⟨touch (r := a.2) h.keep tmp,?_⟩,?_⟩,a.2.get _ _⟩
  · rw [one,h.lane,compare_ok]
  · exact (read_keep _ _ _ _ maskFree).trans h.rem
  · exact (read_keep _ _ _ _ valueFree).trans h.lane

theorem decrement (x : BitVec n) :
    SV.arithmeticWord .sub (known x) (number n 1) = known (x - 1#n) := by
  simp [SV.arithmeticWord,known,number]

theorem advance_run (h : p.Ready s t x) :
    ∃ z, (lower false p.graph.change).runBlock (p.join+5) t = ([],.go (p.join+4) z) ∧
      p.Ready s z (clear x) := by
  let i := p.tmp.single.set t (number n 1)
  have hi : Agree (Unused.marked u) i s :=
    touch (r := p.tmp.single) h.keep (p.hidden _ (by simp))
  have here : p.tmp.remaining.read i = known x :=
    (read_keep _ _ _ _ p.tmp.singleFree).trans h.rem
  let d := p.tmp.dec.set i (known (x-1#n))
  have hd : Agree (Unused.marked u) d s :=
    touch (r := p.tmp.dec) hi (p.hidden _ (by simp))
  have again : p.tmp.remaining.read d = known x :=
    (read_keep _ _ _ _ p.tmp.decFree).trans here
  let c := p.tmp.cleared.set d (known (clear x))
  have hc : Agree (Unused.marked u) c s :=
    touch (r := p.tmp.cleared) hd (p.hidden _ (by simp))
  have hm : ¬Unused.marked u p.tmp.remaining.reg := p.hidden _ (by simp)
  refine ⟨p.tmp.remaining.set c (known (clear x)),p.graph.run p.advance (t := c) ?_ ?_,
    ⟨touch (r := p.tmp.remaining) hc hm,p.tmp.remaining.get _ _⟩⟩
  · simp only [Scratch.advance,Projected.ArraySearch.array_decrement,body,imm,binary,Dispatch.Slot.get,List.nil_append]
    rw [here,decrement,again,and_ok]
    rfl
  · exact (p.send (r := p.tmp.cleared) (d := p.tmp.remaining) p.loop rfl c).trans
      (by unfold c;rw [Dispatch.Slot.get])

#print axioms probe
#print axioms equal
#print axioms decrement
#print axioms advance_run
end Optimizer.Sir.Execution.ArraySearch.Plan

namespace Optimizer.Sir.Execution.ArraySearch.Plan
open Count
variable {u : FiniteUnit} {n e k : Nat} (p : Plan u n e k)
  {s t z : Frame u.code.width} {x : BitVec n}

def Located (i : Nat) (pre : Code u.code.width) (vs : List (Test u.code.width e)) :=
  ∀ ⦃j b⦄, (p.tmp.checks p.join i pre vs)[j]? = some b →
    p.graph.change.blocks (i+j) = some b

theorem current {i pre v vs} (loc : p.Located i pre (v :: vs)) :
    p.graph.change.blocks i = some (p.tmp.check p.join i pre v vs.isEmpty) :=
  loc (j := 0) (by rw [Scratch.checks];rfl)

theorem later {i pre v vs} (loc : p.Located i pre (v :: vs)) : p.Located (i+1) [] vs := by
  intro j b hb
  rw [show i+1+j = i+(j+1) by omega]
  exact loc (by simpa [Scratch.checks] using hb)

def hitAny (s : Frame u.code.width) (x : BitVec n) (vs : List (Test u.code.width e)) :=
  vs.any fun a => p.src.array.lane s.world (first x) == a.1

/-- Only the first comparison needs the CTZ and Load. On a miss
    every later test reuses the lane value and the same mask. -/
theorem walk {i pre} {vs : List (Test u.code.width e)}
    (nonempty : vs ≠ []) (sub : vs ⊆ p.tmp.tests) (loc : p.Located i pre vs)
    (computed : body false u.code.signed pre t = ([],z,none)) (value : p.Loaded s z x) :
    ∃ y, RunBlocks (lower false p.graph.change) i t []
        (.go (if p.hitAny s x vs then p.join+1 else p.join+5) y) ∧ p.Ready s y x := by
  induction vs generalizing t z i pre with
  | nil => contradiction
  | cons v vs ih =>
    obtain ⟨y,run,saved,ready⟩ := p.equal value v (sub List.mem_cons_self)
    have bodyOk : body false u.code.signed (p.tmp.check p.join i pre v vs.isEmpty).instructions t =
        ([],y,none) := by
      simp only [Scratch.check,body_append,computed,body,run,List.nil_append]
    have pick := branch_if ready (p.join+1) (if vs.isEmpty then p.join+5 else i+1)
    cases found : (p.src.array.lane s.world (first x) == v.1) with
    | true =>
      simp only [found,↓reduceIte] at pick
      simp only [hitAny,List.any_cons,found,Bool.true_or,↓reduceIte]
      have enter := p.graph.arrive pick (p.stop true) rfl
      exact ⟨y,.last (p.graph.run (p.current loc) bodyOk enter),saved.toReady⟩
    | false =>
      simp only [found,Bool.false_eq_true,↓reduceIte] at pick
      simp only [hitAny,List.any_cons,found,Bool.false_or]
      cases vs with
      | nil =>
        have enter := p.graph.arrive pick p.advance rfl
        exact ⟨y,.last (p.graph.run (p.current loc) bodyOk enter),saved.toReady⟩
      | cons a rest =>
        have tail := p.later loc
        have enter := p.graph.arrive pick (p.current tail) rfl
        obtain ⟨out,next,endOk⟩ := ih (by simp) (fun _ h => sub (List.mem_cons_of_mem _ h))
          tail (t := y) rfl saved
        exact ⟨out,.cons (p.graph.run (p.current loc) bodyOk enter) next,endOk⟩

theorem compare_run (h : p.Ready s t x) (ne : x ≠ 0) :
    ∃ y, RunBlocks (lower false p.graph.change) (p.join+6) t []
        (.go (if (p.src.array.tests s.world n p.tmp.keys).getLsbD (first x)
          then p.join+1 else p.join+5) y) ∧ p.Ready s y x := by
  obtain ⟨z,computed,ok⟩ := p.probe h ne
  rw [Array.test _ _ _ (valid x ne)]
  simp only [Scratch.keys,List.any_map,Function.comp_def]
  exact p.walk (vs := p.tmp.tests) (by simp [Scratch.tests]) (by simp)
    (fun {_ _} => p.checks) computed ok

#print axioms current
#print axioms later
#print axioms walk
#print axioms compare_run
end Optimizer.Sir.Execution.ArraySearch.Plan

namespace Optimizer.Sir.Execution.ArraySearch.Plan
open Dce Count
variable {u : FiniteUnit} {n e k : Nat} (p : Plan u n e k)
  {s t : Frame u.code.width} {x : BitVec n}

def Answer (s : Frame u.code.width) (x : BitVec n) :=
  nz (x &&& p.src.array.tests s.world n p.tmp.keys)

def Returns (s : Frame u.code.width) (i : Nat) (t : Frame u.code.width) (b : Bool) :=
  ∃ z, RunBlocks (lower false p.graph.change) i t [] (.go p.join z) ∧
    Agree (Unused.marked u) z (p.result s b)

theorem header (h : p.Ready s t x) :
    ∃ y, (lower false p.graph.change).runBlock (p.join+4) t =
        ([],.go (if nz x then p.join+6 else p.join+2) y) ∧ p.Ready s y x := by
  let y := p.tmp.more.set t (flag (nz x))
  have mem : p.Located (p.join+6) (p.tmp.probe p.src) p.tmp.tests :=
    fun {_ _} => p.checks
  have src := p.current (v := p.tmp.head) (vs := p.tmp.tail) mem
  have pick := branch_if (p.tmp.more.get t (flag (nz x))) (p.join+6) (p.join+2)
  refine ⟨y,p.graph.run p.loop (t := y) ?_ ?_,⟨touch (r := p.tmp.more) h.keep
    (p.hidden _ (by simp)),(read_keep _ _ _ _ p.tmp.testFree).trans h.rem⟩⟩
  · simp only [Scratch.loop,body,one,h.rem,reduce_ok,List.nil_append,y]
  · have choice : ∀ {i}, i = (if nz x then p.join+6 else p.join+2) →
        ∃ dst, p.graph.change.blocks i = some dst ∧ dst.params = [] := by
      rintro _ rfl
      split
      · exact ⟨_,src,rfl⟩
      · exact ⟨_,p.stop false,rfl⟩
    obtain ⟨_,there,empty⟩ := choice rfl
    exact p.graph.arrive pick there empty

/-- If a lane misses all keys the next visit has strictly fewer
    possible positions. There is no assumed bound on the lane count. -/
theorem iterations {t : Frame u.code.width} {x : BitVec n} (h : p.Ready s t x) :
    p.Returns s (p.join+4) t (p.Answer s x) := by
  obtain ⟨y,run,ready⟩ := p.header h
  by_cases ne : x = 0
  · subst x
    have done : p.Answer s 0 = false := by simp [Answer,nz]
    rw [done]
    obtain ⟨z,last,post⟩ := p.stop_run s ready.keep false
    exact ⟨z,.cons run last,post⟩
  have more : nz x = true := decide_eq_true ne
  simp only [more,↓reduceIte] at run
  obtain ⟨z,tests,checked⟩ := p.compare_run ready ne
  unfold Answer
  rw [step _ _ ne]
  cases found : (p.src.array.tests s.world n p.tmp.keys).getLsbD (first x) with
  | true =>
    simp only [found,↓reduceIte] at tests
    obtain ⟨out,last,post⟩ := p.stop_run s checked.keep true
    exact ⟨out,.cons run (tests.append last),post⟩
  | false =>
    simp only [found,Bool.false_eq_true,↓reduceIte] at tests
    obtain ⟨v,advance,next⟩ := p.advance_run checked
    obtain ⟨out,last,post⟩ := iterations next
    exact ⟨out,.cons run (tests.append (.cons advance last)),post⟩
termination_by n - first x
decreasing_by exact progress x ne

#print axioms header
#print axioms iterations
end Optimizer.Sir.Execution.ArraySearch.Plan

namespace Optimizer.Sir.Execution.ArraySearch
open Dce Count
variable {u : FiniteUnit} {n e k : Nat}

namespace Plan
variable (p : Plan u n e k) {s t : Frame u.code.width}

theorem visible : Unused.marked u p.src.outer.reg ∧ Unused.marked u p.src.gate.reg := by
  have ins : p.src.expr p.tmp.keys ∈ instructions u :=
    FiniteUnit.rows_subset p.site.found (fun _ b => b.instructions) (by simp)
  have mem : ∀ r ∈ [p.src.outer.reg,p.src.gate.reg], Unused.marked u r := by
    intro r hr
    have m : r ∈ (instructions u).flatMap fun i => (info i).uses :=
      List.mem_flatMap.mpr ⟨_,ins,List.mem_append_left _ hr⟩
    simp [Unused.marked,m]
  exact ⟨mem _ (by simp),mem _ (by simp)⟩

theorem setup_run (h : Agree (Unused.marked u) t s) :
    p.Returns s (p.join+3) t (p.Answer s (p.src.initial s)) := by
  let mask := known (p.src.initial s)
  let a := p.tmp.mask.set t mask
  have keep : Agree (Unused.marked u) a s :=
    touch (r := p.tmp.mask) h (p.hidden _ (by simp))
  have ready : p.Ready s (p.tmp.remaining.set a mask) (p.src.initial s) :=
    ⟨touch (r := p.tmp.remaining) keep (p.hidden _ (by simp)),p.tmp.remaining.get _ _⟩
  obtain ⟨out,rest,last⟩ := p.iterations ready
  refine ⟨out,.cons (p.graph.run p.setup (t := a) ?_ ?_) rest,last⟩
  · simp only [Scratch.setup,body,binary,active,and_ok,List.nil_append,Dispatch.Slot.read,
      h.regs _ p.visible.1,h.regs _ p.visible.2]
    rfl
  · exact (p.send (r := p.tmp.mask) (d := p.tmp.remaining) p.loop rfl a).trans
      (by unfold a;rw [Dispatch.Slot.get])

theorem enters (s : Frame u.code.width) :
    ∃ t, body false u.code.signed p.graph.start s = ([],t,none) ∧
      finish p.graph.change p.graph.route t =
        .go (if p.src.fast s then p.join+1 else p.join+3) t ∧
      Agree (Unused.marked u) t s := by
  have keep : Agree (Unused.marked u) s s := ⟨rfl,fun _ _ => rfl⟩
  change ∃ t, body false u.code.signed (p.tmp.start p.src) s = _ ∧
    finish p.graph.change (p.tmp.route p.src p.join) t = _ ∧ _
  cases f : p.src.flags with
  | none =>
    simp only [Scratch.start,Scratch.route,Source.fast,f,Bool.false_eq_true,↓reduceIte]
    exact ⟨s,rfl,p.graph.arrive (term := .jump _) rfl p.setup rfl,keep⟩
  | some reg =>
    let activeMask := known (bits (p.src.outer.read s) &&& bits (reg.read s))
    let z := p.tmp.activeFlags.set s activeMask
    let v := flag (p.src.fast s)
    have save : Agree (Unused.marked u) z s :=
      touch (r := p.tmp.activeFlags) keep (p.hidden _ (by simp))
    refine ⟨p.tmp.fast.set z v,?_,?_,touch (r := p.tmp.fast) save (p.hidden _ (by simp))⟩
    · simp only [Scratch.start,f,body,binary,active,and_ok,one,Dispatch.Slot.get,reduce_ok,
        List.nil_append,v,Source.fast,z,activeMask]
    · have pick := branch_if (p.tmp.fast.get z (flag (p.src.fast s))) (p.join+1) (p.join+3)
      simp only [Scratch.route,f]
      have good : ∃ dst, p.graph.change.blocks (if p.src.fast s then p.join+1 else p.join+3) =
          some dst ∧ dst.params = [] := by
        split
        · exact ⟨_,p.stop true,rfl⟩
        · exact ⟨_,p.setup,rfl⟩
      obtain ⟨_,there,empty⟩ := good
      exact p.graph.arrive pick there empty

theorem routes : p.graph.Routes false := by
  intro s
  obtain ⟨t,start,route,h⟩ := p.enters s
  have path : p.Returns s (if p.src.fast s then p.join+1 else p.join+3) t
      (p.src.result s p.tmp.keys) := by
    unfold Source.result
    cases p.src.fast s
    · exact p.setup_run h
    · exact p.stop_run s h true
  obtain ⟨out,run,last⟩ := path
  exact ⟨_,out,_,_,_,p.src.compute s p.tmp.keys _,start,route,run,last⟩

def apply (legal : SSA.Valid u) : Expansion.Edit false ⟨u,legal⟩ :=
  if Projected.ArraySearch.saves n p.tmp.keys.length then p.graph.commit legal p.routes
  else Expansion.keep _

#print axioms visible
#print axioms setup_run
#print axioms enters
#print axioms routes
#print axioms apply
end Plan

abbrev Policy (α : Type) := α → ∀ u, Option ((n : Nat) × (e : Nat) × (k : Nat) × Plan u n e k)

def action {α : Type} {four : Bool} (policy : Policy α) : Expansion.Action α four := fun a u =>
  match four with
  | true => Expansion.keep u
  | false =>
    match policy a u.val with
    | some ⟨_,_,_,p⟩ => p.apply u.property
    | none => Expansion.keep u

#print axioms action
end Optimizer.Sir.Execution.ArraySearch

namespace Optimizer.Sir.Execution.ArraySearch.Examples

private def w : Nat → Nat
  | 0 | 1 | 2 | 4 | 6 | 7 | 11 | 12 | 13 => 8
  | 9 => 4
  | 10 => 13
  | _ => 1

private def src (hasFlags : Bool) : Source w 8 13 where
  array := ⟨27,by decide⟩
  outer := ⟨0,rfl⟩
  gate := ⟨1,rfl⟩
  flags := if hasFlags then some ⟨2,rfl⟩ else none
  dst := ⟨3,rfl⟩

private def scratch : Scratch w 8 13 4 where
  activeFlags := ⟨4,rfl⟩
  fast := ⟨5,rfl⟩
  mask := ⟨6,rfl⟩
  remaining := ⟨7,rfl⟩
  more := ⟨8,rfl⟩
  index := ⟨9,rfl⟩
  value := ⟨10,rfl⟩
  single := ⟨11,rfl⟩
  dec := ⟨12,rfl⟩
  cleared := ⟨13,rfl⟩
  yes := ⟨14,rfl⟩
  no := ⟨15,rfl⟩
  head := ⟨0,16,rfl⟩
  tail := [⟨13,17,rfl⟩]
  capacity := by decide
  testFree := by decide
  idxFree := by decide
  valueFree := by decide
  singleFree := by decide
  decFree := by decide
  independent := by simp

private def unit (f : Bool) :=
  straightLine [0,1,2] [(src f).expr scratch.keys,.runtimeEvent 2 [3]]

private def plan (f : Bool) : Plan (unit f) 8 13 4 where
  src := src f
  tmp := scratch
  site := ⟨0,[0,1,2],[],[.runtimeEvent 2 [3]],.ret,rfl⟩
  join := 1
  fresh := by simp [unit,straightLine]
  hidden := by
    have check (xs : List Nat) (live : Dce.Live) (ok : xs.all fun i => !live i) :
        ∀ i ∈ xs, ¬live i := by
      intro i h
      simpa using List.all_eq_true.mp ok i h
    apply check
    cases f <;> decide

private def count (f : Bool) : Nat :=
  if ok : SSA.check (unit f) then
    ((plan f).apply (SSA.check_iff.mp ok)).result.val.keys.length
  else 0

set_option maxHeartbeats 2000000 in
theorem fires : [true,false].map count = [9,9] := by decide +kernel

#print axioms fires
end Optimizer.Sir.Execution.ArraySearch.Examples
