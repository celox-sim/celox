import SirInPlace
import SirJoinPredicate
import SirPackScan

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}
open Fresh
variable {gs : List Group} {ds args : List Nat} {code : Code w} {used : SSA.Set}

/-- Groups and temporary IDs in the order in which Rust creates the
    instructions, starting at the low end. -/
def needed (w : Nat → Nat) : List Group → List Nat
  | [] => []
  | .one .. :: gs => needed w gs
  | .merged xs _ :: gs => span w xs :: needed w gs

def emit (w : Nat → Nat) : List Group → List Nat → Option (Code w × List Nat)
  | [], [] => some ([],[])
  | [], _::_ => none
  | .one x _ :: gs,ds => do
    let (code,args) ← emit w gs ds
    return (code,x::args)
  | .merged .. :: _,[] => none
  | .merged _ seg :: gs,d :: ds => do
    let (code,args) ← emit w gs ds
    return (helper w d seg::code,d::args)

inductive Emitted (w : Nat → Nat) :
    SSA.Set → List Group → List Nat → Code w → List Nat → Prop where
  | nil (used : SSA.Set) : Emitted w used [] [] [] []
  | one {used : SSA.Set} {gs : List Group} {ds args : List Nat} {code : Code w} (x : Nat) (seg : Option Segment)
      (next : Emitted w used gs ds code args) :
      Emitted w used (.one x seg::gs) ds code (x::args)
  | merged {used : SSA.Set} {gs : List Group} {ds args : List Nat} {code : Code w} {d : Nat} {xs : List Nat} (seg : Segment)
      (fresh : ¬used d) (size : w d = span w xs)
      (next : Emitted w (fun r => used r ∨ r = d) gs ds code args) :
      Emitted w used (.merged xs seg::gs) (d::ds) (helper w d seg::code) (d::args)

theorem generate (h : Slots w used (needed w gs) ds) :
    ∃ code args, emit w gs ds = some (code,args) ∧ Emitted w used gs ds code args := by
  induction gs generalizing used ds with
  | nil => cases h; exact ⟨_,_,rfl,.nil _⟩
  | cons g gs ih =>
    cases g with
    | one x seg =>
      obtain ⟨code,args,get,ok⟩ := ih h
      exact ⟨code,x::args,by simp [emit,get],.one x seg ok⟩
    | merged xs seg =>
      rw [needed] at h
      cases h with
      | @cons _ _ _ d _ fresh size next =>
        obtain ⟨code,args,get,ok⟩ := ih next
        exact ⟨helper w d seg::code,d::args,by simp [emit,get],.merged seg fresh size ok⟩

theorem allocated (w : Nat → Nat) (gs : List Group) (used : List Nat) (limit last : Nat)
    (small : last < limit) (room : used.length + (needed w gs).length ≤ limit)
    (old : ∀ g ∈ gs, ∀ r ∈ g.fields, r ∈ used) :
    ∃ v ds code args, reserve limit used last w (needed w gs) = some (v,ds) ∧
      (∀ r ∈ used, v r = w r) ∧ Slots v (fun r => r ∈ used) (needed v gs) ds ∧
      emit v gs ds = some (code,args) ∧ Emitted v (fun r => r ∈ used) gs ds code args := by
  obtain ⟨v,ds,eq,same,slots⟩ := total limit last used (needed w gs) w small room
  have widths : needed v gs = needed w gs := by
    clear slots eq room
    induction gs with
    | nil => rfl
    | cons g gs ih =>
      have tail := ih fun i m => old i (List.mem_cons_of_mem _ m)
      cases g with
      | one => exact tail
      | merged xs seg =>
        have matchWidth : xs.map v = xs.map w :=
          List.map_congr_left fun r m => same _ (old _ List.mem_cons_self _ m)
        simp [needed,tail,span,matchWidth]
  rw [← widths] at slots
  obtain ⟨code,args,get,ok⟩ := generate slots
  exact ⟨v,ds,code,args,eq,same,slots,get,ok⟩

#print axioms generate
#print axioms allocated
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}
open Fresh
variable {gs : List Group} {ds args : List Nat} {code : Code w} {used : SSA.Set}

theorem combine {a b : SSA.Set} {s t v : Frame w}
    (h : FrameLink a s t) (k : FrameLink b t v) (sub : ∀ x, a x → b x) :
    FrameLink a s v :=
  ⟨h.world.trans k.world,fun r m => (h.regs r m).trans (k.regs r (sub r m))⟩

theorem emitted (sg : Nat → Bool) (plan : Emitted w used gs ds code args)
    (good : Built four a s gs) (scope : ∀ x, a x → used x) (link : FrameLink a s t) :
    ∃ z, body four sg code t = ([],z,none) ∧ FrameLink used t z ∧
      bits z args.reverse = bits s (flatten gs.reverse) := by
  induction plan generalizing t with
  | nil => exact ⟨_,rfl,FrameLink.refl ..,rfl⟩
  | @one used gs ds args code x seg next ih =>
    obtain ⟨z,run,rel,eq⟩ := ih (fun _ m => good _ (List.mem_cons_of_mem _ m)) scope link
    have old : a x := (good _ List.mem_cons_self).1
    refine ⟨z,run,rel,?_⟩
    have keep : val z x = val s x := congrArg (Value.mk _) ((combine link rel scope).regs x old).symm
    simp only [List.reverse_cons,flatten,List.flatMap_append,List.flatMap_cons,
      List.flatMap_nil,List.append_nil,Group.fields,bits_append,bits_one,keep]
    exact congrArg (cat · (val s x)) eq
  | @merged used gs ds args code d xs seg fresh size next ih =>
    obtain ⟨shape,allow⟩ := good _ List.mem_cons_self
    let z := write id t d (result four t d seg)
    have holds : FrameLink used t z := retains _ _ fresh
    obtain ⟨v,run,rel,eq⟩ := ih (fun _ m => good _ (List.mem_cons_of_mem _ m))
      (fun _ m => .inl (scope _ m)) (combine link holds scope)
    refine ⟨v,?_,combine holds rel (fun _ m => .inl m),?_⟩
    · simp only [body,helper_step]
      change (let rest := body four sg code z; ([] ++ rest.1,rest.2.1,rest.2.2)) = _
      rw [run]; rfl
    · have kept : val v d = bits s xs := by
        rw [val,← rel.regs d (.inr rfl)]
        simpa only [z,write,↓reduceDIte] using output shape link size allow
      simp only [List.reverse_cons,flatten,List.flatMap_append,List.flatMap_cons,
        List.flatMap_nil,List.append_nil,Group.fields,bits_append,bits_one,kept]
      exact congrArg (cat · (bits s xs)) eq

#print axioms combine
#print axioms emitted
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.InPlace
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {w : Nat → Nat} {sg : Nat → Bool} {a b : SSA.Set}
  {s t : Frame w} {xs ys zs us : Code w} {p : InPlace u} {out : Code u.code.width}

variable {i : Instruction u.code.width} {d r : Nat}

theorem subset (p : InPlace u) : p.pre ⊆ instructions u := by
  apply List.Subset.trans _ (FiniteUnit.rows_subset p.found (fun _ b => b.instructions))
  rw [p.split]
  exact fun _ m => List.mem_append_left _ (List.mem_append_left _ m)

theorem closed (h : Valid u) (ready : p.before d) (mem : i ∈ instructions u)
    (dst : (info i).dst = some d) (use : r ∈ required i) : p.before r := by
  rcases ready with (arg | before) | old
  · exact (h.parameters p.found arg mem dst).elim
  · exact .inl (.inr (h.closed p.found before mem dst use))
  · obtain ⟨j,prev,write⟩ := List.mem_filterMap.mp old
    have unique : (written (instructions u)).Nodup := by
      rw [Copies.written_unit]; exact (List.nodup_append.mp h.unique).2.1
    have eq : i = j := unique_destination (dst := fun i => (info i).dst) unique mem
      (p.subset prev) dst write
    exact (p.scope h).1.uses.input (eq.symm ▸ prev) use

theorem depends {l : Typed.Layout u four} {e : Typed.Expr} (h : Valid u)
    (ready : p.before d) (hit : Join.lookup l d = some e) (use : r ∈ e.uses) :
    p.before r := by
  obtain ⟨line,mem,found⟩ := Typed.Layout.found_some hit
  cases line with
  | other => contradiction
  | expr x g fit =>
    simp at found
    obtain ⟨rfl,rfl⟩ := found
    apply closed h ready (Typed.Layout.member mem) (Typed.Line.expr_dst ..)
    exact (Typed.Expr.operands_eq (m := l.config) _ fit).symm ▸ use

#print axioms subset
#print axioms closed
#print axioms depends
end Optimizer.Sir.Execution.InPlace

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}
open Fresh
variable {gs : List Group} {ds args : List Nat} {code : Code w} {used : SSA.Set}

variable {p : InPlace u} {cfg : Limits} {get : Nat → Option Segment}

theorem dependency (l : Layout u four) (h : Valid u) (cfg : Limits) (n : Nat) (ready : p.before d) :
    (resolve l cfg p.pre n d).src.ready p.before := by
  induction n generalizing d with
  | zero => exact ready
  | succ n ih =>
    rw [resolve]
    split
    · rename_i src off hit
      split
      · exact ih (InPlace.depends h ready hit List.mem_cons_self)
      · exact ready
    · unfold direct
      split
      · split
        · trivial
        · exact ready
      · exact ready

def InScope (a : SSA.Set) (g : Group) :=
  (∀ r, g.base = some r → r.src.ready a) ∧ ∀ x opt, g = .one x opt → a x

theorem single_scope (l : Layout u four) (cfg : Limits) (h : Valid u) (ready : p.before d) :
    InScope p.before (.one d (table l cfg p.pre d)) := by
  constructor
  · intro r hit
    simp only [Group.base,table] at hit
    split at hit
    · contradiction
    · cases hit; exact dependency _ h _ _ ready
  · intro _ _ eq; cases eq; exact ready

def ScopedGroups (a : SSA.Set) (gs : List Group) := ∀ g ∈ gs, InScope a g

theorem push_scope (one : InScope a (.one x (get x))) (old : ScopedGroups a gs) :
    ScopedGroups a (push cfg four w get x gs) := by
  cases gs with
  | nil => exact fun _ m => List.mem_singleton.mp m ▸ one
  | cons g gs =>
    simp only [push]
    split
    · rename_i get
      intro j m
      rcases List.mem_cons.mp m with rfl | rest
      · unfold add at get
        split at get
        · rename_i hit _
          split at get
          · cases get
            constructor
            · intro _ eq
              cases eq
              exact (old g List.mem_cons_self).1 _ hit
            · intro _ _ eq; contradiction
          · contradiction
        · contradiction
      · exact old _ (List.mem_cons_of_mem _ rest)
    · exact fun _ m => (List.mem_cons.mp m).elim (fun e => e ▸ one) (old _)

theorem scan_scope (l : Layout u four) (cfg : Limits) (h : Valid u) (live : ∀ x ∈ xs, p.before x) :
    ScopedGroups p.before (scan cfg four u.code.width (table l cfg p.pre) xs) := by
  unfold scan
  split
  · intro g m
    obtain ⟨x,orig,rfl⟩ := List.mem_map.mp m
    exact single_scope _ _ h (live _ orig)
  · rename_i big; clear big
    induction xs with
    | nil => exact fun _ m => by contradiction
    | cons x xs ih =>
      exact push_scope (single_scope _ _ h (live x List.mem_cons_self))
        (ih (fun _ m => live _ (List.mem_cons_of_mem _ m)))

#print axioms dependency
#print axioms single_scope
#print axioms push_scope
#print axioms scan_scope
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}
open Fresh
variable {gs : List Group} {ds args : List Nat} {code : Code w} {used : SSA.Set}

theorem names (plan : Emitted w used gs ds code args) : written code = ds := by
  induction plan with
  | nil => rfl
  | one _ _ _ ih => exact ih
  | merged seg _ _ _ ih =>
    simp only [written,List.filterMap_cons,helper_name]
    exact congrArg (_ :: ·) ih

theorem prepared (plan : Emitted w used gs ds code args) (ok : ScopedGroups a gs) :
    defined .ret code a ∧ (∀ r ∈ args, after a code r) := by
  induction plan with
  | nil => exact ⟨by intro _ h; contradiction,fun _ m => by contradiction⟩
  | one x seg next ih =>
    obtain ⟨out,live⟩ := ih (fun _ m => ok _ (List.mem_cons_of_mem _ m))
    refine ⟨out,?_⟩
    intro y hy
    rcases List.mem_cons.mp hy with rfl | rest
    · exact .inl ((ok _ List.mem_cons_self).2 _ _ rfl)
    · exact live _ rest
  | @merged used gs ds args code d xs seg _ _ next ih =>
    obtain ⟨out,live⟩ := ih (fun _ m => ok _ (List.mem_cons_of_mem _ m))
    have root := (ok _ List.mem_cons_self).1 seg rfl
    refine ⟨⟨helper_dep root,out.extend fun _ old => .inl old⟩,?_⟩
    intro y hy
    rw [after_cons]
    rcases List.mem_cons.mp hy with rfl | rest
    · exact .inl (.inr (helper_name ..))
    · exact after.mono (fun _ old => .inl old) (live _ rest)

def join (w : Nat → Nat) (code : Code w) (args : List Nat) (d : Nat) :=
  code ++ [Coalesce.packReg d args.reverse]

theorem joined (d : Nat) (plan : Emitted w used gs ds code args) (ok : ScopedGroups a gs) :
    defined .ret (join w code args d) a ∧ written (join w code args d) = ds ++ [d] := by
  obtain ⟨before,live⟩ := prepared plan ok
  refine ⟨before.append ?_,?_⟩
  · exact ⟨fun _ m => live _ (List.mem_reverse.mp m),by intro _ m; contradiction⟩
  · rw [join,written_append,names plan]
    rfl

#print axioms names
#print axioms prepared
#print axioms joined
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}
open Fresh
variable {gs : List Group} {ds args : List Nat} {code : Code w} {used : SSA.Set}

theorem pack_one (four : Bool) (sg : Nat → Bool) (d : Nat) (xs : List Nat) (s : Frame w) :
    body four sg [Coalesce.packReg d xs] s =
      ([],write id s d (Coalesce.low (w d) (bits s xs)).word,none) := rfl

theorem completed (sg : Nat → Bool) (d : Nat) (plan : Emitted w used gs ds code args)
    (scope : ∀ x, a x → used x) (link : FrameLink a s t)
    (good : Built four a s gs) (exactly : flatten gs.reverse = xs) :
    InPlace.Runs four sg (after a [Coalesce.packReg (w := w) d xs])
      [Coalesce.packReg d xs] (join w code args d) s t := by
  obtain ⟨z,done,kept,same⟩ := emitted sg plan good scope link
  rw [exactly] at same
  have rel := combine link kept scope
  unfold InPlace.Runs InPlace.Post
  rw [pack_one,join,body_append,done]
  dsimp only
  rw [pack_one]
  simp only [List.nil_append]
  rw [same]
  refine ⟨trivial,trivial,rel.world,fun _ => ?_⟩
  rw [after_cons,after_nil]
  exact rel.assign _ _

/-- A whole replacement plan. No semantic assumption is made about
    which fields the heuristic will choose to group. -/
structure Job (l : Layout u four) (p : InPlace u) where
  cfg : Limits
  dst : Nat
  fields : List Nat
  site : p.source = [Coalesce.packReg dst fields]
  ids : List Nat
  slots : Slots u.code.width (fun r => r ∈ sites u)
    (needed u.code.width (scan cfg four u.code.width (table l cfg p.pre) fields).reverse) ids

namespace Job
variable {p : InPlace u} (job : Job l p)

abbrev groups := scan job.cfg four u.code.width (table l job.cfg p.pre) job.fields

def low := (emit u.code.width job.groups.reverse job.ids).getD ([],[])
def output := join u.code.width job.low.1 job.low.2 job.dst

theorem generated : Emitted u.code.width (fun r => r ∈ sites u)
    job.groups.reverse job.ids job.low.1 job.low.2 := by
  obtain ⟨code,args,get,h⟩ := generate job.slots
  simpa only [low,groups,get,Option.getD_some] using h

theorem inputs (h : Valid u) : ∀ r ∈ job.fields, p.before r := by
  have use := (p.scope h).2.1.uses
  rw [job.site] at use
  exact use.1

theorem fits (h : Valid u) : InPlace.Fits p job.output job.ids := by
  have ok := scan_scope l job.cfg h (job.inputs h)
  obtain ⟨defined,names⟩ := joined job.dst job.generated
    (a := p.before) (fun _ m => ok _ (List.mem_reverse.mp m))
  refine ⟨?_,job.slots.disjoint,defined⟩
  rw [output,names,job.site]
  exact List.perm_append_comm

theorem correct (h : Valid u) (read : Copies.Explicit u) :
    InPlace.Correct four p job.output := by
  intro s t enter done link
  have ok := facts l p h read enter done
  obtain ⟨all,good⟩ := scanned job.cfg (table_ok job.cfg ok) (job.inputs h)
  unfold InPlace.beyond
  rw [job.site]
  exact completed _ _ job.generated (fun r m => p.old r (.inl m)) link
    (fun _ mem => good _ (List.mem_reverse.mp mem)) (by rw [List.reverse_reverse]; exact all)

theorem sound (h : Valid u) (keys : u.keys.Nodup) (read : Copies.Explicit u) :
    Valid (p.edit job.output).unit ∧ Packed (Execution.lower four u.code)
      (Execution.lower four (p.edit job.output).unit.code) :=
  InPlace.result (job.fits h) h keys read (job.correct h read)

end Job

#print axioms completed
#print axioms Job.generated
#print axioms Job.inputs
#print axioms Job.fits
#print axioms Job.correct
#print axioms Job.sound
end Optimizer.Sir.Execution.Packing
