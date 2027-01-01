import MirKnownExpr
import MirNativeAddress
import MirNativeMask
import MirNativePass
import MirReachability

namespace Optimizer.Mir.Named.Typed
open MirDce Sir.Trace
open Flow (Scope Facts)
variable {E A : Type} {p q : Input E} {ins : Scope} {facts : Facts}

theorem Rewrite.stable (a : Rewrite p q facts) (h : Legal (graph p) ins)
    (inv : Flow.Stable (cfg (graph p) ins) (program (graph p)) (ctrl (graph p)) facts) :
    Legal (graph q) ins ∧ Equivalent p q := by
  have ready := valid h
  constructor
  · apply a.bodies.legal h
    · rw [← lower_eq,← lower_eq]; exact a.lines.same
    · rw [← lower_eq]; exact a.lines.ssa ready.ssa
  · apply a.bodies.shape.all_inputs
    intro e r n
    rw [← lower_eq,← lower_eq]
    rw [← lower_eq] at inv
    exact a.lines.with_stable ready.ssa ready.ctrl.realizes inv
      (.first (start_entry _ _ e r) r) n

#print axioms Rewrite.stable
end Optimizer.Mir.Named.Typed

namespace Optimizer.Mir.Named
open MirDce Sir.Trace
open Flow (Scope SSA SameWrites)
variable {E : Type} {p q : Graph E} {ins : Scope} {i d : Nat} {b : Block E}

variable {e z : Frame E} {snap r : File} {x : Reg} {args : List Reg}
  {eval : Frame E → List Word → Word} {xs ys : List (Op (Frame E))}

theorem phi_in_row (ok : Legal p ins) (found : lookup p i = some b)
    (split : b.code = xs ++ .defn x true args eval :: ys) (snap r : File) (z : Frame E) :
    (exec snap xs (z,r)).1 = z ∧
      ∃ phi ∈ b.phis, phi.op = (.defn x true args eval : Op (Frame E)) := by
  have tail : (.defn x true args eval : Op (Frame E)) ∉
      (b.body.map record ++ [transfer b.id b.exit]) := by
    intro mem
    rcases List.mem_append.mp mem with m | m
    · obtain ⟨op,h,eq⟩ := List.mem_map.mp m
      have valid := ok.ordinary b (Named.found found).2 op h
      cases op with
      | effect => contradiction
      | defn d prior ar f =>
        change prior = false at valid
        subst prior
        simp [record] at eq
    · cases List.mem_singleton.mp m
  rw [Block.code,List.append_assoc] at split
  generalize b.phis = phis at split ⊢
  induction phis generalizing xs r with
  | nil =>
    exact False.elim (tail (by simpa using
      (show _ ∈ ([].map (Phi.op (E := E)) ++ (b.body.map record ++ [transfer b.id b.exit])) by
        rw [split]; simp)))
  | cons h t ih =>
    cases xs with
    | nil =>
      have eq := (List.cons.inj split).1
      exact ⟨rfl,_,List.mem_cons_self,eq⟩
    | cons w ws =>
      obtain ⟨first,rest⟩ := List.cons.inj split
      subst w
      rw [exec_cons]
      obtain ⟨same,phi,mem,eq⟩ := ih (MirDce.step snap h.op (z,r)).2 rest
      exact ⟨same,phi,List.mem_cons_of_mem _ mem,eq⟩

theorem previous (ok : Legal p ins) (lookupAt : lookup p d = some b)
    (pcEq : (ctrl p).pc z = index p d) (legal : (ctrl p).legal (cfg p ins) z)
    (phi : Phi) (mem : phi ∈ b.phis) :
    ∃ i, z.prev = some i ∧ i ∈ phi.sources.map Prod.fst := by
  rw [Flow.Control.legal,pcEq] at legal
  cases prev : z.prev with
  | none =>
    rw [show (ctrl p).previous z = none by simp [ctrl,prev]] at legal
    have first := of_zero ((exists_iff _ _).mpr ⟨_,lookupAt⟩) legal
    rw [(ok.init d first).2 b lookupAt] at mem
    contradiction
  | some i =>
    rw [show (ctrl p).previous z = some (index p i) by simp [ctrl,prev]] at legal
    exact ⟨i,rfl,((ok.sources lookupAt phi mem).2 _).mpr
      ((indexed_edge (ins := ins) ok.toValid).mp legal)⟩

#print axioms phi_in_row
#print axioms previous
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce Sir.Trace
open Flow (Scope SSA SameWrites)
variable {E : Type} {p q : Graph E} {ins : Scope} {i d : Nat} {b : Block E}

variable {e z : Frame E} {snap r : File} {x : Reg} {args : List Reg}
  {eval : Frame E → List Word → Word} {f : Flow.Facts}

theorem selected (ok : Legal p ins) (hd : lookup p d = some b)
    (pcEq : (ctrl p).pc z = index p d) (legal : (ctrl p).legal (cfg p ins) z)
    (phi : Phi) (mem : phi ∈ b.phis) (snap : File) :
    ∃ i y, z.prev = some i ∧ (i,y) ∈ phi.sources ∧
      phi.select z.prev ((phi.sources.map Prod.snd).map snap) = snap y := by
  obtain ⟨i,prev,first⟩ := previous ok hd pcEq legal phi mem
  obtain ⟨pair,m,eq⟩ := List.mem_map.mp first
  have lt : (phi.sources.findIdx (fun x => some x.1 == z.prev)) < phi.sources.length :=
    List.findIdx_lt_length_of_exists ⟨pair,m,by simp [prev,eq]⟩
  have pos := List.getElem?_eq_getElem lt
  have found := List.findIdx_of_getElem?_eq_some pos
  exact ⟨_,_,(beq_iff_eq.mp found).symm,List.getElem_mem lt,
    by rw [Phi.select,List.getElem?_map,List.getElem?_map,pos]; rfl⟩

theorem chosen (ok : Legal p ins) (inv : Flow.Stable (cfg p ins) (program p) (ctrl p) f)
    (hit : Flow.Occurs (cfg p ins) (program p) (ctrl p) (.defn x true args eval) snap e r) :
    ∃ y ∈ args, f y (snap y) ∧ eval e (args.map snap) = snap y := by
  obtain ⟨z,path,pre,post,part,eq⟩ := hit
  have lt := Flow.occurs_lt part
  obtain ⟨d,b,hd,pcEq⟩ := locate z lt
  rw [pcEq,show Flow.block (program p) (index p d) = b.code from row_eq hd] at part
  obtain ⟨same,phi,mem,op⟩ := phi_in_row ok hd part snap snap z
  rw [eq] at same
  change e = z at same
  subst e
  obtain ⟨i,y,prev,pair,choose⟩ :=
    selected ok hd pcEq (path.legal (routes ok).realizes lt) phi mem snap
  have postFacts := (inv.before (routes ok).realizes path lt).2
  rw [Flow.Control.snapshot,show (ctrl p).previous z = some (index p i) by simp [ctrl,prev]] at postFacts
  have value := postFacts y (ok.phi hd phi mem i y pair)
  unfold Phi.op at op
  cases op
  exact ⟨y,List.mem_map.mpr ⟨_,pair,rfl⟩,value,choose⟩

#print axioms selected
#print axioms chosen
end Optimizer.Mir.Named

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce Projected
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def domain : Flow.Domain KnownBits :=
  ⟨unknown,Holds,kbRefine,any,fun _ _ _ l r => refined.mpr ⟨l,r⟩⟩

def remaining (a : KnownBits) := 2^65 - (a.zero.toNat + a.one.toNat)

theorem improve (a b : KnownBits) (changed : a.refine b ≠ a) :
    remaining (a.refine b) < remaining a := by
  have ne : (a.zero ||| b.zero).toNat ≠ a.zero.toNat ∨
      (a.one ||| b.one).toNat ≠ a.one.toNat := by
    by_cases z : a.zero ||| b.zero = a.zero
    · right
      intro h
      exact changed (by simp only [refine,z,BitVec.toNat_inj.mp h])
    · exact .inl fun e => z (BitVec.toNat_inj.mp e)
  have lo (x y : Word) : x.toNat ≤ (x ||| y).toNat := by
    rw [BitVec.toNat_or]; exact Nat.left_le_or
  have hz := lo a.zero b.zero
  have ho := lo a.one b.one
  have z := a.zero.isLt
  have o := a.one.isLt
  simp only [remaining,refine]
  omega

def rank : domain.Rank := ⟨remaining,improve⟩

def reduce (u : Table) (start : KnownBits) (rs : List Reg) :=
  rs.foldl (fun f x => kbJoin f (u x)) start

def combine (u : Table) : List Reg → KnownBits
  | [] => unknown
  | x::xs => reduce u (u x) xs

theorem reduce_ok {u : Table} {rs : List Reg}
    (h : a.Holds x ∨ ∃ y ∈ rs, (u y).Holds x) : (reduce u a rs).Holds x := by
  induction rs generalizing a with
  | nil => exact h.resolve_right (by simp)
  | cons i rs ih =>
    apply ih (a := a.join (u i))
    rcases h with first | ⟨y,mem,good⟩
    · exact .inl (joined (.inl first))
    rcases List.mem_cons.mp mem with rfl | m
    · exact .inl (joined (.inr good))
    · exact .inr ⟨y,m,good⟩

theorem common {u : Table} {rs : List Reg} {v : Reg} (m : v ∈ rs) (h : (u v).Holds x) :
    (combine u rs).Holds x := by
  cases rs with
  | nil => contradiction
  | cons a l =>
    apply reduce_ok
    rcases List.mem_cons.mp m with rfl | mem
    · exact .inl h
    · exact .inr ⟨_,mem,h⟩

#print axioms improve
#print axioms reduce_ok
#print axioms common
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def divisor (a : KnownBits) := a.value.filter (fun v => Arithmetic.power v.toNat)

def divide (a b : KnownBits) (rem : Bool) :=
  match b.divisor with
  | none => unknown
  | some v => if rem then a.truncate (v-1) else a.shr (v.ctz.setWidth 8).toNat

theorem power_data (h : b.Holds y) (hit : b.divisor = some z) :
    z = y ∧ y ≠ 0 ∧ Arithmetic.power y.toNat := by
  obtain ⟨eq,pow⟩ := Option.filter_eq_some_iff.mp hit
  obtain rfl := determined h eq
  refine ⟨rfl,?_,pow⟩
  intro hz; subst z
  contradiction

theorem modulo (x : Word) (pow : Arithmetic.power y.toNat) (nz : y ≠ 0) :
    x % y = x &&& (y-1) := by
  have pos : 0 < y.toNat := Nat.pos_of_ne_zero fun h => nz (BitVec.eq_of_toNat_eq h)
  have eq : y.toNat = 2^y.toNat.log2 := of_decide_eq_true pow
  rw [← BitVec.toNat_inj,BitVec.toNat_umod,BitVec.toNat_and,
    BitVec.toNat_sub_of_le (BitVec.le_def.mpr (show (1 : Word).toNat ≤ y.toNat from pos)),eq]
  exact (Nat.and_two_pow_sub_one_eq_mod _ _).symm

theorem quotient (x : Word) (pow : Arithmetic.power y.toNat) (nz : y ≠ 0) :
    x / y = x >>> (y.ctz.setWidth 8).toNat := by
  have small : (y.ctz.setWidth 8).toNat < 64 :=
    by rw [← Algebra.count64 pow nz,count]; exact Nat.mod_lt _ (by decide)
  conv => lhs; rhs; rw [← shift_count pow nz]
  exact BitVec.udiv_twoPow_eq_of_lt small

theorem division (h : a.Holds x) (k : b.Holds y) (rem : Bool) (f : Word → Word) :
    (a.divide b rem).Holds (Native.unsigned rem f x y) := by
  unfold divide
  split
  · exact any _
  next v hit =>
    obtain ⟨rfl,nz,pow⟩ := power_data k hit
    rw [Native.unsigned,if_neg nz]
    split
    · rw [modulo _ pow nz]; exact trunc h _
    · rw [quotient _ pow nz]; exact right h _

#print axioms power_data
#print axioms modulo
#print axioms quotient
#print axioms division
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Native.Knowledge
open MirDce Named Uses
open Arithmetic (KnownBits)
open Arithmetic.KnownBits
open Flow (Query Reached Occurs Stable)
variable {E : Type} {xs : Input E} {ins : Flow.Scope}
  {e : Frame E} {r snap : File} {u : Table} {d : Reg} {i : Inst E}

abbrev op (i : Inst E) := Expansion.op i
abbrev program (xs : Input E) := Named.program (graph xs)

def special (u : Table) : Extra → KnownBits
  | .divide rem x y _ => (u x).divide (u y) rem
  | .pair .. => unknown
  | .guarded g k x y t f => pick (both (u g).truth ((u x).check (u y) k)) (u t) (u f)

theorem special_ok {v : Extra} (h : Arithmetic.Available (facts u) v.args r) :
    (special u v).Holds (v.value r) := by
  cases v with
  | divide => exact division (h _ List.mem_cons_self) (h _ (by simp [Extra.args])) _ _
  | pair => exact any _
  | guarded =>
    exact choose (guarded (condition (h _ List.mem_cons_self))
      (checks (h _ (by simp [Extra.args])) (h _ (by simp [Extra.args])) _))
      (h _ (by simp [Extra.args])) (h _ (by simp [Extra.args]))

theorem width {n : Nat} (x : BitVec n) :
    (unknown.truncate (low n)).Holds (x.setWidth 64) := by
  apply limited
  ext i hi
  rw [BitVec.getElem_and,low_bit n hi,BitVec.getElem_setWidth]
  by_cases lt : i < n
  · simp [lt]
  · rw [BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt lt)]; simp

def infer (u : Table) : Inst E → KnownBits
  | .scalar (.calc _ v) => compute u v
  | .scalar (.load _ n _) | .mem (.load _ n _) _ => unknown.truncate (low n)
  | .extra _ v => special u v
  | _ => unknown

theorem written (r : File) (d : Reg) (x : Word) : write r (some d) x d = x := by
  simp [write]

theorem computed (i : Inst E) (dest : destination (op i) = some d) (e : Frame E) (snap : File)
    (h : Arithmetic.Available (facts u) (ordinary (op i)) r) :
    (infer u i).Holds ((MirDce.step snap (op i) (e,r)).2 d) := by
  cases i with
  | extra dst v =>
    cases dest
    have eq : op (E := E) (.extra d v) = (v.lower d).op := rfl
    rw [eq,Extra.emits]; simp only [written]
    exact special_ok h
  | scalar i =>
    cases i with
    | «calc» dst v =>
      rw [op,Expansion.pure,show destination (Arithmetic.code (E := Frame E) dst v) = some dst from
        Arithmetic.calc_dst _ _] at dest
      cases dest
      rw [op,Expansion.pure,Arithmetic.evaluates]; simp only [written]
      rw [op,Expansion.pure,show ordinary (Arithmetic.code (E := Frame E) d v) = v.inputs from
        Arithmetic.calc_args _ _] at h
      exact correct h
    | load dst n f =>
      cases dest
      change Holds _ (write r (some d) ((f e.world).setWidth 64) d)
      rw [written]
      exact width _
    | other => exact any _
  | mem a addr =>
    cases a with
    | store => exact any _
    | load dst n f =>
      cases dest
      simp only [op,Expansion.op,Inst.lower,Access.lower,Arithmetic.Inst.op,Arithmetic.Inst.lower,
        Branch.lower,Access.eval,record,MirDce.step,exec,written]
      exact width _

#print axioms special_ok
#print axioms width
#print axioms written
#print axioms computed
end Optimizer.Mir.Native.Knowledge

namespace Optimizer.Mir.Native
open MirDce Named Uses
open Flow (Query Domain)
open Knowledge (op program)
variable {E α : Type} {xs : Input E} {ins : Flow.Scope}

structure Predictor (E α : Type) where
  domain : Domain α
  rank : domain.Rank
  merge : (Reg → α) → List Reg → α
  infer : (Reg → α) → Inst E → α
  from_phi : ∀ {rs d v} {u : Reg → α}, d ∈ rs → domain.test (u d) v → domain.test (merge u rs) v
  from_inst : ∀ {u : Reg → α} {r : File} {d : Reg} (i : Inst E),
    destination (op i) = some d → ∀ e snap,
    Arithmetic.Available (fun d => domain.test (u d)) (ordinary (op i)) r →
    domain.test (infer u i) ((MirDce.step snap (op i) (e,r)).2 d)

namespace Predictor
variable (a : Predictor E α) {b : Block E}

def phi (v : Phi) : Query α :=
  let args := v.sources.map Prod.snd
  ⟨v.dst,args,fun u => a.merge u args⟩

def query (i : Inst E) : Option (Query α) :=
  (destination (op i)).map (fun d => ⟨d,reads (op i),fun u => a.infer u i⟩)

def queries (xs : Input E) := xs.flatMap fun b =>
  b.phis.map a.phi ++ b.body.filterMap a.query

abbrev Correct (xs : Input E) (ins : Flow.Scope) :=
  a.domain.Sound (cfg (graph xs) ins) (program xs) (ctrl (graph xs))

theorem row (h : b ∈ xs) : (Typed.erase b.lower).code ∈ program xs :=
  List.mem_map.mpr ⟨_,List.mem_map.mpr ⟨_,List.mem_map_of_mem h,rfl⟩,rfl⟩

theorem phi_ok (ok : Valid xs ins) (m : b ∈ xs) (v : Phi) (mem : v ∈ b.phis) :
    a.Correct xs ins (a.phi v) := by
  have here : v.op ∈ (Typed.erase b.lower).code :=
    List.mem_append_left _ (List.mem_append_left _ (List.mem_map_of_mem mem))
  apply a.domain.rule ok.ssa (List.mem_flatten.mpr ⟨_,row m,here⟩) rfl
  intro u stable snap e r hit
  obtain ⟨d,md,h,eq⟩ := chosen ok stable hit
  change a.domain.test (a.merge u _) (write r (some v.dst) _ v.dst)
  rw [Knowledge.written,if_pos rfl,eq]
  exact a.from_phi md h

theorem inst_ok (ok : Valid xs ins) (m : b ∈ xs) (i : Inst E) (mem : i ∈ b.body)
    {t : Query α} (eq : a.query i = some t) : a.Correct xs ins t := by
  have here : op i ∈ (Typed.erase b.lower).code :=
    List.mem_append_left _ (List.mem_append_right _
      (List.mem_map.mpr ⟨_,List.mem_map.mpr ⟨_,List.mem_map_of_mem mem,rfl⟩,rfl⟩))
  obtain ⟨d,dest,rfl⟩ := Option.map_eq_some_iff.mp eq
  apply a.domain.rule ok.ssa (List.mem_flatten.mpr ⟨_,row m,here⟩) dest
  intro u stable snap e r hit
  exact a.from_inst i dest e snap (Flow.Stable.args stable ok.ssa (routes ok).realizes hit)

theorem all (ok : Valid xs ins) : ∀ t ∈ a.queries xs, a.Correct xs ins t := by
  intro t mt
  obtain ⟨b,m,hit⟩ := List.mem_flatMap.mp mt
  rcases List.mem_append.mp hit with before | after
  · obtain ⟨v,h,rfl⟩ := List.mem_map.mp before
    exact a.phi_ok ok m v h
  · obtain ⟨i,mem,eq⟩ := List.mem_filterMap.mp after
    exact a.inst_ok ok m i mem eq

end Predictor

#print axioms Predictor.row
#print axioms Predictor.phi_ok
#print axioms Predictor.inst_ok
#print axioms Predictor.all
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native.Knowledge
open MirDce Named Uses
open Arithmetic (KnownBits)
open Arithmetic.KnownBits
open Flow (Query Reached Occurs Stable)
variable {E : Type} {xs : Input E} {ins : Flow.Scope}
  {e : Frame E} {r snap : File} {u : Table} {d : Reg} {i : Inst E}

def engine (E : Type) : Predictor E KnownBits where
  domain := domain
  rank := rank
  merge := combine
  infer := infer
  from_phi m h := common m h
  from_inst i eq e snap h := computed i eq e snap h

def Sound (xs : Input E) (ins : Flow.Scope) (u : Table) :=
  Stable (cfg (graph xs) ins) (program xs) (ctrl (graph xs)) (facts u)

def analyze (xs : Input E) (u : Table) :=
  domain.solve rank ((engine E).queries xs) u

def empty : Table := fun _ => unknown

theorem initial (xs : Input E) (ins : Flow.Scope) : Sound xs ins empty :=
  domain.initial _ _ _

theorem inferred (ok : Valid xs ins) (h : Sound xs ins u) :
    Sound xs ins (analyze xs u) :=
  domain.solved rank ok.ssa ((engine E).all ok) h

theorem from_scratch (ok : Valid xs ins) :
    Sound xs ins (analyze xs empty) := inferred ok (initial _ _)

#print axioms initial
#print axioms inferred
#print axioms from_scratch
end Optimizer.Mir.Native.Knowledge

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

theorem inductive_facts (ctrl : Realizes g p c)
    (input : ∀ x, g.inputs x → ∀ w, f x w)
    (row : ∀ e r, Reached g p c e r → c.pc e < p.length →
      Have f (c.snapshot g p e) r → RowFacts f (block p (c.pc e)) e r) :
    Stable g p c f := by
  have before (e r) (path : Reached g p c e r) (lt : c.pc e < p.length) :
      Have f (incoming g p (c.pc e)) r ∧ Have f (c.snapshot g p e) r := by
    induction path with
    | first entry =>
      simp only [Control.snapshot,entry.2,entry.1]
      exact ⟨fun d m => input d (m _ .first) _,fun d m => input d m _⟩
    | @next e z r q prev here eq ih =>
      have last := ctrl.jump _ (prev.legal ctrl here) here r
      rw [eq] at last
      obtain ⟨fromEdge,edge⟩ := last lt
      obtain ⟨now,saved⟩ := ih here
      have post := prefix_facts (row e r prev here saved) now (List.append_nil _).symm
      rw [eq] at post
      rw [Control.snapshot,fromEdge]
      exact ⟨fun d m => post d (flow edge m),post⟩
  refine ⟨input,?_⟩
  rintro i snap e r ⟨z,path,pre,tail,part,eq⟩
  have lt := occurs_lt part
  exact row _ _ path lt (before _ _ path lt).2 part eq

theorem Stable.weaken (old : Stable g p c f) {h : Facts}
    (sub : ∀ d w, f d w → h d w) : Stable g p c h :=
  ⟨fun d hd v => sub _ _ (old.inputs d hd v),
   fun hit d dest => sub _ _ (old.result hit d dest)⟩

#print axioms inductive_facts
#print axioms Stable.weaken
end Optimizer.Mir.Flow
