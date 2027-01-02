import SirRunner

namespace Optimizer.Sir.Execution.Grouping
variable {A B α β : Type}

structure Filters (A : Type) where
  shape : A → A → Bool
  fingerprint : A → A → Bool

structure Class (A : Type) where
  rep : A
  aliases : List A

def Class.members (c : Class A) := c.rep :: c.aliases

def Class.valid (key : A → B) (c : Class A) :=
  ∀ x ∈ c.members, key x = key c.rep

def members (cs : List (Class A)) := cs.flatMap Class.members

def Valid (key : A → B) (cs : List (Class A)) := ∀ c ∈ cs, Class.valid key c

variable [DecidableEq B] (key : A → B) (f : Filters A)

def accepts (x y : A) :=
  Projected.Grouping.reuse (f.shape x y) (f.fingerprint x y) (decide (key x = key y))

theorem exact_match {x y : A} (hit : accepts key f x y) : key x = key y := by
  have same := (Bool.and_eq_true_iff.mp hit).2
  rw [Projected.Grouping.grouping_body] at same
  exact of_decide_eq_true same

/-- Shape and fingerprint results need no collision-freedom assumptions. -/
theorem collision {x y : A} (h : key x ≠ key y) : accepts key f x y = false := by
  cases e : accepts key f x y with
  | false => rfl
  | true => exact (h (exact_match key f e)).elim

def insert (x : A) : List (Class A) → List (Class A)
  | [] => [⟨x,[]⟩]
  | c :: cs =>
    if accepts key f c.rep x then { c with aliases := c.aliases ++ [x] } :: cs
    else c :: insert x cs

def classify (addresses : List A) := addresses.foldl (fun cs x => insert key f x cs) []

theorem insert_valid (x : A) {cs : List (Class A)} (h : Valid key cs) :
    Valid key (insert key f x cs) := by
  induction cs with
  | nil => simp [Valid,Class.valid,Class.members,insert]
  | cons c cs ih =>
    have head := h c List.mem_cons_self
    have tail : Valid key cs := fun _ m => h _ (List.mem_cons_of_mem c m)
    rw [insert]
    split
    · rename_i hit
      intro t mt
      rcases List.mem_cons.mp mt with rfl | rest
      · intro y hy
        rcases List.mem_cons.mp hy with rfl | alias
        · rfl
        rcases List.mem_append.mp alias with old | extra
        · exact head _ (List.mem_cons_of_mem _ old)
        · rw [List.mem_singleton.mp extra]
          exact (exact_match key f hit).symm
      · exact tail t rest
    · intro t mt
      rcases List.mem_cons.mp mt with rfl | rest
      · exact head
      · exact ih tail t rest

theorem insert_members (x : A) (cs : List (Class A)) :
    List.Perm (members (insert key f x cs)) (x :: members cs) := by
  induction cs with
  | nil => exact List.Perm.refl _
  | cons c cs ih =>
    rw [insert]
    split
    · simp only [members,List.flatMap_cons,Class.members,List.cons_append,List.append_assoc]
      exact ((List.perm_middle).cons _).trans (List.Perm.swap _ _ _)
    · change List.Perm (c.members ++ members (insert key f x cs)) (x :: (c.members ++ members cs))
      exact (ih.append_left _).trans List.perm_middle
#print axioms exact_match
#print axioms collision
#print axioms insert_valid
#print axioms insert_members
end Optimizer.Sir.Execution.Grouping

namespace Optimizer.Sir.Execution.Grouping
variable {A B α β : Type}

variable [DecidableEq B] (key : A → B) (f : Filters A)

theorem classify_from (addresses : List A) (cs : List (Class A)) (valid : Valid key cs) :
    let out := addresses.foldl (fun acc x => insert key f x acc) cs
    Valid key out ∧ List.Perm (members out) (addresses ++ members cs) := by
  induction addresses generalizing cs with
  | nil => exact ⟨valid,List.Perm.refl _⟩
  | cons x xs ih =>
    have sub := ih _ (insert_valid key f x valid)
    exact ⟨sub.1,sub.2.trans (((insert_members key f x cs).append_left xs).trans List.perm_middle)⟩

theorem classification (addresses : List A) :
    Valid key (classify key f addresses) ∧ List.Perm (members (classify key f addresses)) addresses := by
  have h := classify_from key f addresses [] (by simp [Valid])
  exact ⟨h.1,by simpa only [show members ([] : List (Class A)) = [] from rfl,List.append_nil] using h.2⟩

theorem separate {addresses : List A} (unique : addresses.Nodup) :
    (members (classify key f addresses)).Nodup :=
  (classification key f addresses).2.nodup_iff.mpr unique

/-- The order supplied by sorting does not affect coverage or the
    equality of members. Representatives may differ across orders. -/
theorem sorted {addresses order : List A} (permutation : List.Perm order addresses)
    (unique : addresses.Nodup) :
    let cs := classify key f order
    Valid key cs ∧ (members cs).Nodup ∧ ∀ x, x ∈ addresses ↔ ∃ c ∈ cs, x ∈ c.members := by
  obtain ⟨valid,covered⟩ := classification key f order
  refine ⟨valid,separate key f (permutation.nodup_iff.mpr unique),?_⟩
  intro x
  exact (covered.trans permutation).mem_iff.symm.trans List.mem_flatMap

theorem collision_case :
    let f : Filters Nat := ⟨fun _ _ => true,fun _ _ => true⟩
    let key := fun a : Nat => [a % 2]
    (classify key f [0,1,2,3]).map Class.members = [[0,2],[1,3]] := by rfl

variable {c : Class A} {cs : List (Class A)}

theorem distinct (h : (members (c :: cs)).Nodup) :
    c.rep ∉ c.aliases ∧ c.members.Nodup ∧ (members cs).Nodup ∧
    (∀ x ∈ c.members, x ∉ members cs) := by
  change (c.members ++ members cs).Nodup at h
  obtain ⟨head,tail,apart⟩ := List.nodup_append.mp h
  exact ⟨(List.nodup_cons.mp head).1,head,tail,fun x hx m => apart x hx x m rfl⟩
#print axioms classify_from
#print axioms classification
#print axioms separate
#print axioms sorted
#print axioms collision_case
#print axioms distinct
end Optimizer.Sir.Execution.Grouping

namespace Optimizer.Sir.Execution.Grouping
variable {A B α β : Type}

def batch (xs : List (List α)) := xs.flatten

def split : List Nat → List β → List (List β)
  | [], _ => []
  | n :: ns, out => Projected.Grouping.chunk n out :: split ns (out.drop n)

/-- The pass manager accepts a mutable slice. Give each position an
    arbitrary output without assuming anything about other positions. -/
theorem restore (xs : List (List α)) (out : List (List β))
    (sizes : xs.map List.length = out.map List.length) :
    split (xs.map List.length) (batch out) = out := by
  rw [sizes]
  clear sizes
  induction out with
  | nil => rfl
  | cons head rest ih =>
    simp only [List.map_cons,split,batch,List.flatten_cons,Projected.Grouping.grouping_chunk,
      List.take_left,List.drop_left]
    exact congrArg (head :: ·) ih

theorem batch_map (xs : List (List α)) (output : α → β) :
    split (xs.map List.length) ((batch xs).map output) = xs.map (List.map output) := by
  have eq : (batch xs).map output = batch (xs.map (List.map output)) := by
    induction xs with
    | nil => rfl
    | cons head rest ih =>
      simp only [batch,List.flatten_cons,List.map_append,List.map_cons] at *
      rw [ih]
  rw [eq]
  apply restore
  simp [List.map_map,Function.comp_def]

def queue (group : A → List α) (cs : List (Class A)) := cs.map (fun c => group c.rep)

theorem ordered (group : A → List α) (cs : List (Class A)) (output : α → β) :
    let work := queue group cs
    split (work.map List.length) ((batch work).map output) =
      cs.map (fun c => (group c.rep).map output) := by
  dsimp only
  rw [batch_map]
  simp [queue,List.map_map,Function.comp_def]

theorem example_lengths :
    split [0,2,0,1,0] ([7,8,9] : List Nat) = [[],[7,8],[],[9],[]] := rfl
#print axioms restore
#print axioms batch_map
#print axioms ordered
#print axioms example_lengths
end Optimizer.Sir.Execution.Grouping

namespace Optimizer.Sir.Execution.Grouping
variable {A B α β : Type}

variable {cs : List (Class A)} {c d : Class A} {x : A}

theorem owner (unique : (members cs).Nodup) (hc : c ∈ cs) (hd : d ∈ cs)
    (a : x ∈ c.members) (b : x ∈ d.members) : c = d := by
  induction cs with
  | nil => contradiction
  | cons e rest ih =>
    obtain ⟨_,_,tail,apart⟩ := distinct unique
    rcases List.mem_cons.mp hc with rfl | cl <;> rcases List.mem_cons.mp hd with rfl | dl
    · rfl
    · exact (apart _ a (List.mem_flatMap.mpr ⟨_,dl,b⟩)).elim
    · exact (apart _ b (List.mem_flatMap.mpr ⟨_,cl,a⟩)).elim
    · exact ih tail cl dl

theorem own (c : Class A) : c.rep ∈ c.members := List.mem_cons_self

theorem never_cleared (unique : (members cs).Nodup) (hc : c ∈ cs) :
    c.rep ∉ cs.flatMap Class.aliases := by
  intro m
  obtain ⟨d,hd,alias⟩ := List.mem_flatMap.mp m
  have eq := owner unique hc hd (own c) (List.mem_cons_of_mem _ alias)
  subst d
  have nd := (List.pairwise_flatMap.mp unique).1 c hc
  exact (List.nodup_cons.mp nd).1 alias

variable [DecidableEq A]

def clear (cs : List (Class A)) (group : A → List α) (a : A) :=
  if a ∈ cs.flatMap Class.aliases then [] else group a

theorem retained (unique : (members cs).Nodup) (group : A → List α) :
    queue (clear cs group) cs = queue group cs := by
  apply List.map_congr_left
  intro c hc
  exact if_neg (never_cleared unique hc)

def write : List (Class A) → List (List β) → A → List β
  | c :: rest, xs :: more, a => if a = c.rep then xs else write rest more a
  | _, _, _ => []

theorem scatter (unique : (members cs).Nodup) (hc : c ∈ cs) (result : A → List β) :
    write cs (cs.map (fun d => result d.rep)) c.rep = result c.rep := by
  induction cs with
  | nil => contradiction
  | cons d ds ih =>
    rw [List.map_cons,write]
    split
    · rename_i eq
      rw [eq]
    · rename_i ne
      rcases List.mem_cons.mp hc with rfl | tail
      · exact (ne rfl).elim
      · exact ih (distinct unique).2.2.1 tail
#print axioms owner
#print axioms own
#print axioms never_cleared
#print axioms retained
#print axioms scatter
end Optimizer.Sir.Execution.Grouping

namespace Optimizer.Sir.Execution.Grouping
variable {A B α β : Type}

variable [DecidableEq A] {cs : List (Class A)} {c : Class A} {x : A}

def fill (c : Class A) (old : A → List β) : A → List β :=
  if Projected.Grouping.skip c.aliases.isEmpty then old
  else fun a => if a ∈ c.aliases then old c.rep else old a

def propagate (cs : List (Class A)) (old : A → List β) := cs.foldl (fun m cl => fill cl m) old

theorem untouched (old : A → List β) (outside : x ∉ c.aliases) : fill c old x = old x := by
  simp [fill,Projected.Grouping.grouping_skip]
  split <;> simp [outside]

theorem written (old : A → List β) (m : x ∈ c.members) : fill c old x = old c.rep := by
  rcases List.mem_cons.mp m with rfl | tail
  · unfold fill
    split <;> simp
  · have nonempty : c.aliases.isEmpty = false := by
      cases h : c.aliases with
      | nil => simp [h] at tail
      | cons => rfl
    simp [fill,Projected.Grouping.grouping_skip,nonempty,tail]

theorem outside (old : A → List β) (h : x ∉ members cs) : propagate cs old x = old x := by
  induction cs generalizing old with
  | nil => rfl
  | cons d rest ih =>
    have tail : x ∉ members rest := fun m => h (List.mem_append_right d.members m)
    have head : x ∉ d.aliases :=
      fun m => h (List.mem_append_left _ (List.mem_cons_of_mem _ m))
    exact (ih _ tail).trans (untouched old head)

theorem filled (unique : (members cs).Nodup) (hc : c ∈ cs)
    (old : A → List β) (m : x ∈ c.members) : propagate cs old x = old c.rep := by
  induction cs generalizing old with
  | nil => contradiction
  | cons d rest ih =>
    obtain ⟨_,_,tail,apart⟩ := distinct unique
    rcases List.mem_cons.mp hc with rfl | cl
    · exact (outside _ (apart _ m)).trans (written old m)
    have fresh : c.rep ∉ d.aliases := fun h =>
      apart _ (List.mem_cons_of_mem _ h) (List.mem_flatMap.mpr ⟨_,cl,own c⟩)
    exact (ih tail cl _).trans (untouched old fresh)

def cached (cs : List (Class A)) (group : A → List α) (output : α → β) :=
  let rows := queue (clear cs group) cs
  let chunks := split (rows.map List.length) ((batch rows).map output)
  propagate cs (write cs chunks)

theorem copied (unique : (members cs).Nodup) (hc : c ∈ cs) (m : x ∈ c.members)
    (group : A → List α) (output : α → β) :
    cached cs group output x = (group c.rep).map output := by
  unfold cached
  rw [retained unique]
  have eq := ordered group cs output
  dsimp only at eq
  rw [eq,filled unique hc _ m]
  exact scatter unique hc (fun a => (group a).map output)
#print axioms untouched
#print axioms written
#print axioms outside
#print axioms filled
#print axioms copied
end Optimizer.Sir.Execution.Grouping

namespace Optimizer.Sir.Execution.Grouping
variable {A B α β : Type}

variable [DecidableEq A] [DecidableEq B] (group : A → List α) (body : α → B)
    (f : Filters A) (addresses : List A)

def classes := classify (fun a => (group a).map body) f addresses

def representatives := batch (queue group (classes group body f addresses))

def rows (output : α → β) := cached (classes group body f addresses) group output

/-- The callback sees each representative at its original position
    within the flattened queue. The final result at every address is
    some entire optimized representative whose original code matched
    that address, with no assumption about collisions or sorting. -/
theorem result (unique : addresses.Nodup) {a : A} (h : a ∈ addresses) :
    ∃ rep ∈ addresses,
      (group a).map body = (group rep).map body ∧
      group rep ⊆ representatives group body f addresses ∧
      ∀ {γ : Type} (output : α → γ),
        rows group body f addresses output a = (group rep).map output := by
  let key := fun x => (group x).map body
  obtain ⟨valid,nd,cover⟩ := sorted key f (List.Perm.refl _) unique
  obtain ⟨c,mem,hit⟩ := (cover a).mp h
  refine ⟨c.rep,(cover _).mpr ⟨c,mem,own c⟩,valid c mem _ hit,?_,?_⟩
  · intro i m
    exact List.mem_flatten.mpr ⟨group c.rep,List.mem_map.mpr ⟨c,mem,rfl⟩,m⟩
  · exact fun {_} output => copied nd mem hit group output

theorem same_input (unique : addresses.Nodup) {a : A} (h : a ∈ addresses) :
    rows group body f addresses body a = (group a).map body := by
  obtain ⟨_,_,eq,_,out⟩ := result group body f addresses unique h
  exact (out body).trans eq.symm

theorem sizes (unique : addresses.Nodup) {a : A} (h : a ∈ addresses) (output : α → β) :
    (rows group body f addresses output a).length = (group a).length := by
  obtain ⟨rep,_,eq,_,out⟩ := result group body f addresses unique h
  rw [out,List.length_map]
  simpa only [List.length_map] using congrArg List.length eq.symm

theorem duplicate_empty :
    let group : Nat → List Nat := fun a => if a % 2 = 0 then [] else [1,2]
    let f : Filters Nat := ⟨fun _ _ => true,fun _ _ => true⟩
    let out := rows group id f [0,1,2,3] (· + 5)
    out 0 = [] ∧ out 1 = [6,7] ∧ out 2 = [] ∧ out 3 = [6,7] := by
  exact ⟨rfl,rfl,rfl,rfl⟩
#print axioms result
#print axioms same_input
#print axioms sizes
#print axioms duplicate_empty
end Optimizer.Sir.Execution.Grouping
