import SirJoinPredicate
import SirMotion
import SirPacking
import SirReadDiamond
import SirSSAPipeline

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected

open SV Alu

def unary : PairReduction → Unary
  | .all => .redAnd
  | .any => .redOr
  | .parity => .redXor

def numeric : PairReduction → Numeric
  | .all => .band
  | .any => .bor
  | .parity => .bxor

def op (r : PairReduction) : IntegerOp :=
  ⟨pairOp r, by cases r <;> decide⟩

theorem pair {u v m : Nat} (r : PairReduction) (sg t : Bool) (a : Word u) (b : Word v) (p : Word m)
    (bits : List.ofFn (decode p) = List.ofFn (decode b) ++ List.ofFn (decode a))
    (hu : u = 1) (hv : v = 1) (hn : n = 1) :
    (unary r).apply n sg p = Alu.eval (numeric r) t n a b := by
  subst u v n
  simp only [List.ofFn_succ,List.ofFn_zero,List.cons_append,List.nil_append] at bits
  rw [← encode_decode (Alu.eval ..),← encode_decode (Unary.apply ..),conforms]
  congr 1
  funext j
  have e : j = 0 := Subsingleton.elim _ _
  subst j
  cases r <;> simp only [unary,Unary.apply,same,and_reduction,Logic.reduce_value,
    ← reduce_truth,xor_reduction,bits,numeric,Numeric.spec] <;>
    cases decode b 0 <;> cases decode a 0 <;> rfl

theorem binary {y packed : Nat} (mode : Sccp.Mode) (s : Frame w) (r : PairReduction)
    (hp : s.regs packed = packWord (w packed) (operands s [x,y]))
    (sizeOk : span w [x,y] = w packed) (accept : rejectPair (w x) (w y) = false)
    (one : w d = 1) :
    Expr.eval mode d s (.unary (unary r) packed) = Expr.eval mode d s (.binary (op r) x y) := by
  have bits := pack_bits (operands s [x,y]) ((size ..).trans sizeOk)
  rw [← hp] at bits
  change List.ofFn (decode (s.regs packed)) = List.ofFn (decode (s.regs y)) ++
    (List.ofFn (decode (s.regs x)) ++ []) at bits
  rw [List.append_nil] at bits
  simp [reject_pair] at accept
  have law := pair r (mode.signed packed) (mode.signed x) _ _ _ bits accept.1 accept.2 one
  cases r <;> exact law

#print axioms pair
#print axioms binary
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
open Typed.Layout
variable {u : FiniteUnit} {four : Bool} {l : Layout u four}
    {p : Nat} {a : SSA.Set} {v : Frame u.code.width} {r : Result u.code.width d}

def pairOf : Unary → Option PairReduction
  | .redAnd => some .all
  | .redOr => some .any
  | .redXor => some .parity
  | _ => none

def foldPair (l : Layout u four) (d p : Nat) (o : Unary) : Option (Result u.code.width d) := do
  let t ← pairOf o
  let [x,y] ← args l p | none
  if Motion.count u p != 1 || span u.code.width [x,y] != u.code.width p ||
      rejectPair (u.code.width x) (u.code.width y) then none
  else some ⟨.binary (op t) x y,trivial⟩

theorem folded {o : Unary} (h : foldPair l d p o = some r)
    (fit : (Expr.unary o p).Fits u.code.width d) (ready : a p) (f : l.Available a v) :
    r.val.eval l.config d v = Expr.eval l.config d v (.unary o p) := by
  obtain ⟨t,get,next⟩ := Option.bind_eq_some_iff.mp h
  have red : o = unary t := by cases o <;> cases get <;> rfl
  subst o
  have sizeOk : u.code.width d = 1 := by cases t <;> exact fit
  obtain ⟨xs,hit,rule⟩ := Option.bind_eq_some_iff.mp next
  split at rule
  · split at rule
    · contradiction
    · rename_i ok
      cases rule
      simp at ok
      exact (binary l.config v t (values f ready hit) ok.1.2 ok.2 sizeOk).symm
  · contradiction

def consumer (l : Layout u four) (act : Action) (d : Nat) : Expr → Option (Result u.code.width d)
  | .slice p k => slice l act d p k
  | .unary o p =>
    match act with
    | .inner => none
    | .privateFields => foldPair l d p o
  | _ => none

def transform (l : Layout u four) (act : Action) : Transform l where
  choose := consumer l act
  correct := by
    intro d e r s a h fit uses facts
    cases e with
    | slice p k => exact sliced h (uses p List.mem_cons_self) facts
    | unary o p =>
      cases act with
      | inner => contradiction
      | privateFields => exact folded h fit (uses p List.mem_cons_self) facts
    | _ => contradiction

def rewrite (l : Layout u four) (act : Action) := (transform l act).rewrite

theorem sound (l : Layout u four) (act : Action) (h : Valid u) :
    Related (Execution.lower four u.code) (Execution.lower four ((rewrite l act).run h).code) ∧
    Valid ((rewrite l act).run h) := ⟨(rewrite l act).sound h,(rewrite l act).preserves h⟩

#print axioms folded
#print axioms transform
#print axioms sound
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

/-- A load can cross stores (including observed stores) and commits
    when no bit in its footprint changes. Unknown calls block motion. -/
def avoids (x o n : Nat) : Instruction w → Bool
  | .store y l m .. | .observedStore y l m .. | .commit _ y l m _ => apart x o n y l m
  | .effect .. | .localOp (.other (.region _)) => false
  | _ => true

theorem unaffected {x o n p : Nat} (lo : o ≤ p) (hi : p < o+n)
    (ok : avoids x o n i) (four : Bool) (sg : Nat → Bool) (s : Frame w) :
    (execute four sg i s).2.1.world x p = s.world x p := by
  have stay (y l m : Nat) (write : Nat → Cell) (h : apart x o n y l m) :
      store s.world y l m write x p = s.world x p :=
    if_neg fun mem => apart_safe h ⟨rfl,lo,hi⟩ mem
  cases i with
  | store | observedStore => exact stay _ _ _ _ ok
  | commit src dst l m => exact stay dst l m (fun j => s.world src (l+j)) ok
  | effect => contradiction
  | localOp li =>
    cases li with
    | other ext => cases ext <;> first | contradiction | rfl
    | _ => rfl
  | _ => rfl

theorem untouched {x o n : Nat} (ok : ∀ i ∈ xs, avoids x o n i)
    (four : Bool) (sg : Nat → Bool) (s : Frame w) :
    load (body four sg xs s).2.1.world x o n = load s.world x o n := by
  apply load_eq_of_cells
  intro p lo hi
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    have one := unaffected lo hi (ok i List.mem_cons_self) four sg s
    rw [body]
    generalize execute four sg i s = step at *
    obtain ⟨es,t,stop⟩ := step
    cases stop with
    | some => exact one
    | none => exact (ih (fun j m => ok _ (List.mem_cons_of_mem _ m)) t).trans one

inductive Mobile (four : Bool) (sg : Nat → Bool) (xs : Code w) : Instruction w → Prop where
  | op {i : Instruction w} (registers : Motion.RegisterOnly four sg i) : Mobile four sg xs i
  | read (d x o : Nat) (ok : ∀ i ∈ xs, avoids x o (w d) i) : Mobile four sg xs (.load d x o)

#print axioms unaffected
#print axioms untouched
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution
open SSA Dce

/-- Replace a contiguous instruction sequence. New names use the
    pre-reserved part of the width map, outside all existing SSA sites. -/
structure InPlace (u : FiniteUnit) where
  pc : Nat
  block : Block u.code.width
  pre : Code u.code.width
  source : Code u.code.width
  rest : Code u.code.width
  found : u.code.blocks pc = some block
  split : block.instructions = pre ++ source ++ rest

namespace InPlace
variable {u : FiniteUnit} (p : InPlace u)

abbrev start := available u p.pc p.block.params
abbrev before := after p.start p.pre
abbrev beyond := after p.before p.source

def edit (ys : Code u.code.width) : Point u :=
  ⟨p.pc,p.pre ++ ys ++ p.rest,p.block.term,fun _ m => FiniteUnit.target_block p.found m⟩

theorem scope (h : Valid u) :
    Scoped .ret p.pre p.start ∧ Scoped .ret p.source p.before ∧
      Scoped p.block.term p.rest p.beyond := by
  have sc := h.scope p.found
  rw [p.split,List.append_assoc] at sc
  exact ⟨sc.parts.1,sc.parts.2.parts⟩

theorem old (r : Nat) (hr : p.beyond r) : r ∈ sites u := by
  rcases hr with ((m | ⟨j,q,hb,_,_,m⟩) | m) | m
  · exact Diamond.Site.owned_mem (u := u) (i := p.pc)
      (by rw [at_block p.found]; exact List.mem_append_left _ m)
  · exact Diamond.Site.owned_mem (u := u) (i := j)
      (by rw [at_block hb]; exact List.mem_append.mpr m)
  · apply Diamond.Site.owned_mem (i := p.pc)
    rw [at_block p.found,decls,p.split,written_append,written_append]
    exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_left _ m))
  · apply Diamond.Site.owned_mem (i := p.pc)
    rw [at_block p.found,decls,p.split,written_append,written_append]
    exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_right _ m))

end InPlace

#print axioms InPlace.scope
#print axioms InPlace.old
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.InPlace
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {w : Nat → Nat} {sg : Nat → Bool} {a b : SSA.Set}
  {s t : Frame w} {xs ys zs us : Code w} {p : InPlace u} {out : Code u.code.width}

def Post (a : SSA.Set) (l r : Outcome w) :=
  l.1 = r.1 ∧ l.2.2 = r.2.2 ∧ l.2.1.world = r.2.1.world ∧
    (l.2.2 = none → FrameLink a l.2.1 r.2.1)

abbrev Runs (four : Bool) (sg : Nat → Bool) (a : SSA.Set) (xs ys : Code w) (s t : Frame w) :=
  Post a (body four sg xs s) (body four sg ys t)

theorem sequence (first : Runs four sg a xs ys s t)
    (next : (body four sg xs s).2.2 = none →
      FrameLink a (body four sg xs s).2.1 (body four sg ys t).2.1 →
      Runs four sg b zs us (body four sg xs s).2.1 (body four sg ys t).2.1) :
    Runs four sg b (xs ++ zs) (ys ++ us) s t := by
  simp only [Runs,Post] at first next ⊢
  rw [body_append,body_append]
  generalize body four sg xs s = l, body four sg ys t = r at *
  obtain ⟨es,x,status⟩ := l
  obtain ⟨fs,y,mode⟩ := r
  obtain ⟨events,stop,world,link⟩ := first
  simp only at events stop
  subst fs mode
  cases status with
  | some => exact ⟨rfl,rfl,world,by simp⟩
  | none =>
    obtain ⟨same,post⟩ := next rfl (link rfl)
    exact ⟨congrArg (es ++ ·) same,post⟩

def Correct (four : Bool) (p : InPlace u) (out : Code u.code.width) :=
  ∀ s t, Entered u four p.pc s →
    (body four u.code.signed p.pre s).2.2 = none →
    FrameLink p.before (body four u.code.signed p.pre s).2.1 t →
    Runs four u.code.signed p.beyond p.source out (body four u.code.signed p.pre s).2.1 t

theorem evaluate (h : Valid u) (read : Copies.Explicit u) (ok : Correct four p out)
    {s t : Frame u.code.width} (enter : Entered u four p.pc s) (link : FrameLink p.start s t) :
    Runs four u.code.signed (after p.start p.block.instructions)
      p.block.instructions (p.edit out).code s t := by
  obtain ⟨pre,_,rest⟩ := p.scope h
  have plain : ∀ i ∈ p.pre ++ p.source ++ p.rest, (info i).readsAll = false := by
    rw [← p.split]
    exact fun i m => read _ (FiniteUnit.rows_subset p.found (fun _ b => b.instructions) m)
  change Runs _ _ _ _ (p.pre ++ out ++ p.rest) _ _
  rw [p.split,after_append,after_append]
  refine sequence (sequence (a := p.before) (link.same_body pre.uses ?_ four u.code.signed)
    (fun done ready => ok s _ enter done ready)) (a := p.beyond) ?_
  · exact fun _ m => plain _ (List.mem_append_left _ (List.mem_append_left _ m))
  · exact fun _ state => state.same_body rest.uses (fun _ m => plain _ (List.mem_append_right _ m)) _ _

theorem sound (h : Valid u) (read : Copies.Explicit u) (ok : Correct four p out) :
    Packed (lower four u.code) (lower four (p.edit out).unit.code) := by
  apply Point.sound h read
  intro b hb s t enter link
  have eq : p.block = b := Option.some.inj (p.found.symm.trans hb)
  subst b
  obtain ⟨ev,status,world,carry⟩ := evaluate h read ok enter link
  refine ⟨(Point.eval u four p.block.instructions p.block.term s).2,.last ?_,?_⟩
  · rw [Point.runs hb]
    exact Prod.ext ev rfl
  · simp only [Point.eval,← status]
    cases done : (body four u.code.signed p.block.instructions s).2.2 with
    | some => exact .exit _ world
    | none => exact Point.terminal h enter p.found done (carry done)

#print axioms sequence
#print axioms evaluate
#print axioms sound
end Optimizer.Sir.Execution.InPlace

namespace Optimizer.Sir.Execution.InPlace
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {w : Nat → Nat} {sg : Nat → Bool} {a b : SSA.Set}
  {s t : Frame w} {xs ys zs us : Code w} {p : InPlace u} {out : Code u.code.width}

structure Fits (p : InPlace u) (out : Code u.code.width) (extra : List Nat) : Prop where
  outputs : (written out).Perm (written p.source ++ extra)
  fresh : extra.Nodup ∧ ∀ r ∈ extra, r ∉ sites u
  inputs : defined .ret out p.before

variable {extra : List Nat} {i r : Nat}

theorem graph (p : InPlace u) (out : Code u.code.width) :
    edges (p.edit out).unit = edges u := by
  funext j
  simp only [edges,Point.unit,Point.change,Option.map_map]
  cases hb : u.code.blocks j with
  | none => rfl
  | some b =>
    by_cases eq : j = p.pc
    · subst j
      rw [p.found] at hb
      cases hb
      simp [Point.block,edit]
    · simp [Point.block,edit,eq]

theorem local_names (ok : Fits p out extra) :
    (owned (p.edit out).unit p.pc).Perm (owned u p.pc ++ extra) := by
  have hb : (p.edit out).unit.code.blocks p.pc =
      some ⟨p.block.params,p.pre ++ out ++ p.rest,p.block.term⟩ := by
    simp [Point.unit,Point.change,p.found,Point.block,edit]
  rw [at_block hb,at_block p.found]
  change (p.block.params ++ written (p.pre ++ out ++ p.rest)).Perm
    ((p.block.params ++ written p.block.instructions) ++ extra)
  rw [p.split,written_append,written_append,written_append,written_append]
  simp only [List.append_assoc]
  apply List.Perm.append_left
  apply List.Perm.append_left
  exact (ok.outputs.append_right _).trans (by rw [List.append_assoc]; exact List.perm_append_comm.append_left _)

theorem other_names (ne : i ≠ p.pc) (out : Code u.code.width) :
    owned (p.edit out).unit i = owned u i := by
  cases hb : u.code.blocks i <;> simp [owned,Point.unit,Point.change,Point.block,edit,ne,hb]

theorem includes (ok : Fits p out extra) (i : Nat) :
    owned u i ⊆ owned (p.edit out).unit i := by
  by_cases eq : i = p.pc
  · subst i
    exact fun _ h => (local_names ok).mem_iff.mpr (List.mem_append_left _ h)
  · rw [other_names eq]; exact fun _ h => h

theorem unique (ok : Fits p out extra) (h : Valid u) (keys : u.keys.Nodup) :
    (sites (p.edit out).unit).Nodup := by
  apply distinct_sites (u := (p.edit out).unit) keys
  · intro i _
    by_cases eq : i = p.pc
    · subst i
      apply (local_names ok).nodup_iff.mpr
      exact List.nodup_append.mpr ⟨h.owned _,ok.fresh.1,fun x m y n e =>
        ok.fresh.2 _ n (e ▸ Diamond.Site.owned_mem m)⟩
    · rw [other_names eq]
      exact h.owned _
  · intro i _ j _ r hi hj
    have inside (k : Nat) (mem : r ∈ owned (p.edit out).unit k) :
        r ∈ owned u k ∨ k = p.pc ∧ r ∈ extra := by
      by_cases eq : k = p.pc
      · subst k
        exact (List.mem_append.mp ((local_names ok).mem_iff.mp mem)).imp_right fun m => ⟨rfl,m⟩
      · rw [other_names eq] at mem; exact .inl mem
    rcases inside i hi with a | ⟨rfl,a⟩ <;> rcases inside j hj with b | ⟨rfl,b⟩
    · exact h.owner a b
    · exact (ok.fresh.2 _ b (Diamond.Site.owned_mem a)).elim
    · exact (ok.fresh.2 _ a (Diamond.Site.owned_mem b)).elim
    · rfl

#print axioms graph
#print axioms local_names
#print axioms other_names
#print axioms includes
#print axioms unique
end Optimizer.Sir.Execution.InPlace

namespace Optimizer.Sir.Execution.InPlace
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {w : Nat → Nat} {sg : Nat → Bool} {a b : SSA.Set}
  {s t : Frame w} {xs ys zs us : Code w} {p : InPlace u} {out : Code u.code.width}

variable {extra : List Nat}

theorem new_scope (ok : Fits p out extra) (h : Valid u) :
    defined p.block.term (p.pre ++ out ++ p.rest) p.start := by
  obtain ⟨pre,_,rest⟩ := p.scope h
  apply (pre.uses.append ok.inputs).append
  rw [after_append]
  apply rest.uses.extend
  exact fun _ m => m.imp_right fun r => ok.outputs.mem_iff.mpr (List.mem_append_left _ r)

theorem preserves (ok : Fits p out extra) (h : Valid u) (keys : u.keys.Nodup) :
    Valid (p.edit out).unit := by
  refine ⟨?_,unique ok h keys,?_⟩
  · intro i hi
    rw [graph]
    exact h.reachable i hi
  · intro i v hv
    obtain ⟨src,hb,rfl⟩ := Option.map_eq_some_iff.mp hv
    rw [Point.params_block]
    apply defined.extend (a := available u i src.params)
    · by_cases eq : i = p.pc
      · subst i
        rw [p.found] at hb
        cases hb
        simpa only [Point.block,edit,↓reduceIte] using new_scope ok h
      · simpa only [Point.block,edit,eq,↓reduceIte] using h.uses i src hb
    · rintro r (m | old)
      · exact .inl m
      · obtain ⟨j,ne,dom,m⟩ := prior_iff.mp old
        exact .inr (prior_iff.mpr ⟨j,ne,by unfold dominates; rw [graph]; exact dom,includes ok _ m⟩)

theorem result (ok : Fits p out extra) (h : Valid u) (keys : u.keys.Nodup)
    (read : Copies.Explicit u) (sem : Correct four p out) :
    Valid (p.edit out).unit ∧ Packed (lower four u.code) (lower four (p.edit out).unit.code) :=
  ⟨preserves ok h keys,sound h read sem⟩

#print axioms new_scope
#print axioms preserves
#print axioms result
end Optimizer.Sir.Execution.InPlace

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

open Branchify

/-- Match the per-object write positions. A partial write to the same
    object also blocks a reload of an untouched region. -/
def unchanged (addr : Nat) : Instruction w → Bool
  | .store dst .. | .observedStore dst .. | .commit _ dst .. => addr != dst
  | .effect .. | .localOp (.other (.region _)) => false
  | _ => true

theorem avoids_range {addr off n : Nat} {i : Instruction w} (h : unchanged addr i) :
    avoids addr off n i := by
  cases i with
  | store | observedStore | commit =>
    simp only [unchanged] at h
    simp [avoids,Schedule.apart,h]
  | localOp op =>
    cases op with
    | other e => cases e <;> first | contradiction | rfl
    | _ => rfl
  | effect => contradiction
  | _ => rfl

def getLoad : Instruction w → Option (Nat × Nat × Nat)
  | .load r addr off => some (r,addr,off)
  | _ => none

def findLoad (w : Nat → Nat) (d : Nat) : Code w → Option (Nat × Nat)
  | [] => none
  | i::rest =>
    match getLoad i with
    | some (r,addr,off) =>
      if d = r then
        if canRead true (!rest.all (unchanged addr)) then some (addr,off) else none
      else findLoad w d rest
    | none => findLoad w d rest

theorem load_site (h : findLoad w d pre = some (x,k)) :
    ∃ front back, pre = front ++ Instruction.load d x k :: back ∧
      ∀ i ∈ back, avoids x k (w d) i := by
  induction pre with
  | nil => contradiction
  | cons i rest ih =>
    have skip (miss : findLoad w d rest = some (x,k)) :
        ∃ front back, i :: rest = front ++ Instruction.load d x k :: back ∧
            ∀ j ∈ back, avoids x k (w d) j := by
      obtain ⟨front,back,rfl,ok⟩ := ih miss
      exact ⟨i::front,back,rfl,ok⟩
    rw [findLoad] at h
    split at h
    · rename_i get
      split at h
      · split at h
        · rename_i eq yes
          simp only [can_read,Bool.true_and,Bool.not_not] at yes
          cases h
          subst d
          cases i <;> cases get
          exact ⟨[],rest,rfl,fun _ m => avoids_range (List.all_eq_true.mp yes _ m)⟩
        · contradiction
      · exact skip h
    · exact skip h

theorem read_back (h : findLoad w d pre = some (x,k))
    (nd : (written pre).Nodup) (read : ∀ i ∈ pre, (info i).readsAll = false)
    (done : (body four sg pre s).2.2 = none) :
    let t := (body four sg pre s).2.1
    t.regs d = Partial.loaded four (load t.world x k (w d)) := by
  obtain ⟨front,back,rfl,ok⟩ := load_site h
  have keep : d ∉ written back := by
    rw [written_append] at nd
    exact (List.nodup_cons.mp (show (d::written back).Nodup from (List.nodup_append.mp nd).2.1)).1
  have safe := fun j (m : j ∈ back) => read j (List.mem_append_right _ (List.mem_cons_of_mem _ m))
  rw [body_append] at done ⊢
  generalize body four sg front s = out at *
  rcases out with ⟨events,t,_|err⟩
  · let z := write id t d (Partial.loaded four (load t.world x k (w d)))
    change (body four sg back z).2.1.regs d =
      Partial.loaded four (load (body four sg back z).2.1.world x k (w d))
    rw [preserves_reg safe keep,untouched ok]
    simp [z,write]
  · contradiction

#print axioms avoids_range
#print axioms load_site
#print axioms read_back
end Optimizer.Sir.Execution.Packing
