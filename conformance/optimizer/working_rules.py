"""Working-store liveness. Read the key checks, kill and deletion predicates."""

import re

from dce_rules import BRANCH, CALL, EDGE
from typed_rules import blocks, check_inputs, closure_type, find, headers, match, unique


def from_source(function, one, path):
    source = re.sub(r"//[^\n]*", "", path.read_text())
    source = "".join(source.split())
    comparisons = one(
        re.escape(
            "implWorkingKey{fnfrom_access(access:MemoryAccess<'_,RegionedAbsoluteAddr>)->Option<Self>{"
            "ifaccess.addr.region!=WORKING_REGION{returnNone;}letoffset=access.offset.constant_bit_offset()?;"
            "offset.checked_add(access.width)?;Some(Self{addr:access.addr.absolute_addr(),offset,bits:access.width,})}"
            "fnend(self)->usize{self.offset+self.bits}"
        ) +
        r"fnoverlaps\(self,other:Self\)->bool\{self\.addr==other\.addr&&self\.offset(<|<=)other\.end\(\)"
        r"&&other\.offset(<|<=)self\.end\(\)\}fncovers\(self,other:Self\)->bool\{self\.addr==other\.addr"
        r"&&self\.offset(<|<=)other\.offset&&other\.end\(\)(<|<=)self\.end\(\)\}\}",
        source,
    )
    one(re.escape("access.addr.region==WORKING_REGION&&WorkingKey::from_access(access).is_none()"),
        function(path, "may_observe_untracked_working_bits"))
    keep = one(
        re.escape("lettransfer=&store_transfers[&key];if!unknown&&!transfer.overlapping_reads.iter()."
                  "any(|&read|live.contains(read)){keep[index]=") +
        "(false|true)" +
        re.escape(";changed=true;}if!unknown{for&readin&transfer.covered_reads{live.remove(read);}}"),
        source,
    )
    return comparisons, keep


def method(text, name):
    return unique(
        (s[3:-1] for s in headers(text)
         if s.startswith("fn dead_working_stores::<impl at ") and s.endswith(f">::{name}(")),
        f"WorkingKey::{name}",
    )


def overlaps(text):
    return method(text, "overlaps")


def covers(text):
    return method(text, "covers")


def checked(text):
    g = blocks(text, method(text, "from_access"))
    ty = "celox_design::RegionedAbsoluteAddrBase<celox_design::StateObjectId>"
    region = match(
        g["bb0"], f"$a = no_retag copy (_1.0: &{ty}); $r = copy ((*$a).0: u32); "
        "$flag = Ne(move $r, const celox_design::WORKING_REGION); " + BRANCH,
    )
    done = match(g[region["yes"]], "_0 = Option::<WorkingKey>::None; goto -> @end;")
    match(g[done["end"]], "return;")
    offset = match(
        g[region["no"]], "$p = no_retag copy (_1.1: &celox_sir::SIROffset); "
        "$v = celox_sir::SIROffset::constant_bit_offset(copy $p)" + CALL,
    )

    def unwrap(opt):
        result = match(
            g[opt["next"]], "$tagged = <Option<usize> as Try>::branch(move $v)" + CALL, v=opt["v"],
        )
        branch = match(
            g[result["next"]], "$tag = discriminant($tagged); switchInt(move $tag) -> "
            "[0: @ok, 1: @none, otherwise: @bad];", tagged=result["tagged"],
        )
        match(g[branch["none"]], "_0 = <Option<WorkingKey> as FromResidual<Option<!>>>::from_residual("
              "const Option::<!>::None)" + CALL, next=done["end"])
        return g[branch["ok"]], result["tagged"]

    code, src = unwrap(offset)
    add = match(code, "$k = copy (($tagged as Continue).0: usize); $n = copy (_1.2: usize); "
                "$v = core::num::<impl usize>::checked_add(copy $k, move $n)" + CALL, tagged=src)
    code, src = unwrap(add)
    addr = match(code, f"$hi = copy (($tagged as Continue).0: usize); $obj = no_retag copy (_1.0: &{ty}); "
                 "$a = RegionedAbsoluteAddrBase::<StateObjectId>::absolute_addr(copy $obj)" + CALL, tagged=src)
    match(g[addr["next"]], "$bits = copy (_1.2: usize); $key = WorkingKey { addr: move $a, offset: copy $k, "
          "bits: move $bits }; _0 = Option::<WorkingKey>::Some(move $key); goto -> @end;",
          a=addr["a"], k=add["k"], **done)


def compare(text, cover):
    g = blocks(text, covers(text) if cover else overlaps(text))
    ty = "celox_design::AbsoluteAddrBase<celox_design::StateObjectId>"
    same = match(
        g["bb0"], f"$a = &(_1.0: {ty}); $b = &(_2.0: {ty}); "
        "$flag = <AbsoluteAddrBase<StateObjectId> as PartialEq>::eq(move $a, move $b)" + CALL,
    )
    branch = match(g[same["next"]], BRANCH, flag=same["flag"])
    end = match(g[branch["no"]], "_0 = const false; goto -> @end;")
    match(g[end["end"]], "return;")
    first = g[branch["yes"]]
    if cover:
        left = match(first, "$k = copy (_1.1: usize); $j = copy (_2.1: usize); "
                     "$flag = %cmp(move $k, move $j); " + BRANCH, no=branch["no"])
        rhs = match(g[left["yes"]], "$x = WorkingKey::end(copy _2)" + CALL)
        right = match(g[rhs["next"]], "$y = WorkingKey::end(copy _1)" + CALL)
        x = rhs["x"]
    else:
        lhs = match(first, "$k = copy (_1.1: usize); $j = WorkingKey::end(copy _2)" + CALL)
        left = match(g[lhs["next"]], "$flag = %cmp(move $k, move $j); " + BRANCH,
                     k=lhs["k"], j=lhs["j"], no=branch["no"])
        right = match(g[left["yes"]], "$x = copy (_2.1: usize); $y = WorkingKey::end(copy _1)" + CALL)
        x = right["x"]
    last = match(g[right["next"]], "_0 = %cmp(move $x, move $y); goto -> @end;", x=x, y=right["y"], **end)
    return tuple({"Lt": "<", "Le": "<="}[c["cmp"]] for c in (left, last))


def deletion(text):
    name = "eliminate_stores"
    g = blocks(text, name)
    pred = name + "::{closure#5}"
    f = closure_type(text, pred)
    inner = blocks(text, pred)
    test = match(inner["bb0"], "$k = copy (*_2); $s = no_retag copy ((*_1).0: "
                 "&optimizer::passes::analysis::dead_working_stores::LiveBits); "
                 "_0 = LiveBits::contains(copy $s, copy $k)" + CALL)
    match(inner[test["next"]], "return;")
    lookup = find(g, "WorkingKey, StoreTransfer, BuildHasherDefault<FxHasher>> as Index<&WorkingKey>>::index(")
    data = match(lookup.split("; ")[-1], "$table = <std::collections::HashMap<WorkingKey, StoreTransfer, "
                 "BuildHasherDefault<FxHasher>> as Index<&WorkingKey>>::index(move $m, copy $k)" + EDGE)
    unknown = match(g[data["next"]], "$flag = copy $unknown; " + BRANCH)
    overlaps = match(g[unknown["no"]], "$p = &((*$table).0: std::vec::Vec<usize>); "
                     "$vec = <Vec<usize> as Deref>::deref(move $p)" + EDGE, table=data["table"])
    iterator = match(g[overlaps["next"]], "$it = core::slice::<impl [usize]>::iter(copy $vec)" + EDGE,
                     vec=overlaps["vec"])
    use = match(g[iterator["next"]], "$p = &mut $it; $r = &$live; $fn = %closure { live: move $r }; "
                "$flag = <std::slice::Iter<'_, usize> as Iterator>::any::<%closure>(move $p, move $fn)" + EDGE,
                it=iterator["it"], closure=f)
    hit = match(g[use["next"]], BRANCH, flag=use["flag"], yes=unknown["yes"])
    index = match(g[hit["no"]], "$p = &mut $keep; $slot = <Vec<bool> as IndexMut<usize>>::index_mut("
                  "move $p, copy $index)" + EDGE)
    store = match(g[index["next"]], "(*$slot) = const %value; $changed = const true; goto -> @next;",
                  slot=index["slot"], next=unknown["yes"])
    check_inputs(text, name, keep=index["keep"], index=index["index"], unknown=unknown["unknown"], live=use["live"])
    return store["value"]


def from_mir(text):
    checked(text)
    return compare(text, False) + compare(text, True), deletion(text)


def emit(data):
    comparisons, keep = data
    lo, hi, first, last = ("≤" if token == "<=" else "<" for token in comparisons)
    return f"""
namespace Optimizer.Projected

def workingKey (working : Bool) (k n limit : Nat) := working && decide (k + n ≤ limit)

def workingOverlap (a k n b j m : Nat) :=
  decide (a = b ∧ k {lo} j + m ∧ j {hi} k + n)

def workingCovers (a k n b j m : Nat) :=
  decide (a = b ∧ k {first} j ∧ j + m {last} k + n)

def workingKeep (unknown used : Bool) := if !unknown && !used then {keep} else true

theorem working_key (w : Bool) (k n l : Nat) :
    workingKey w k n l = (w && decide (k + n ≤ l)) := by rfl

theorem working_overlap (a k n b j m : Nat) :
    workingOverlap a k n b j m = decide (a = b ∧ k < j + m ∧ j < k + n) := by rfl

theorem working_covers (a k n b j m : Nat) :
    workingCovers a k n b j m = decide (a = b ∧ k ≤ j ∧ j + m ≤ k + n) := by rfl

theorem working_keep (x y : Bool) : workingKeep x y = (x || y) := by cases x <;> cases y <;> rfl

#print axioms working_key
#print axioms working_overlap
#print axioms working_covers
#print axioms working_keep
end Optimizer.Projected
"""
