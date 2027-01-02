"""Read the direct publication edit applied to both original lanes."""

import re

from sir_parallel_rules import complete, reader

REWRITE = "rewrite_direct_publication"
STAGED = REWRITE + "::{closure#0}"
EDIT = REWRITE + "::{closure#1}"


def from_source(function, one, path):
    source = function(path, REWRITE)
    expected = """
fn rewrite_direct_publication(
    unit: &mut ExecutionUnit<RegionedAbsoluteAddr>,
    direct: &crate::HashSet<AbsoluteAddr>,
) {
    let staged = |address: &RegionedAbsoluteAddr| {
        matches!(address.region, REGIONA | REGIONB)
            && direct.contains(&address.absolute_addr())
    };
    for block in unit.blocks.values_mut() {
        block
            .instructions
            .retain_mut(|instruction| match instruction {
                SIRInstruction::Commit(source, destination, ..) => {
                    !(direct.contains(&source.absolute_addr())
                        && source.absolute_addr() SAME destination.absolute_addr()
                        && (staged(source) || staged(destination)))
                }
                SIRInstruction::Load(_, address, ..) | SIRInstruction::Store(address, ..) => {
                    if staged(address) {
                        address.region = REPLACEMENT;
                    }
                    KEEP
                }
                _ => OTHER,
            });
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for field in ("REGIONA", "REGIONB", "REPLACEMENT"):
        pattern = pattern.replace(field, r"((?:STABLE|WORKING|SPARSE_WORKING)_REGION)")
    for field in ("KEEP", "OTHER"):
        pattern = pattern.replace(field, "(true|false)")
    return one("^" + pattern.replace("SAME", "(==|!=)") + "$", source)


def from_mir(text):
    p = reader(text, REWRITE)
    p.normal("$staged = Closure { direct: copy _2 }; $_a = &mut ((*_1).1: Graph); $blocks = "
             "Graph::values_mut(move $_a)")
    p.normal("$items = <WriteBlocks as IntoIterator>::into_iter(move $blocks)")
    p.block("$it = move $items; goto -> @loop;")
    p.at("loop").normal("$_a = &mut $it; $current = <WriteBlocks as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($current); switchInt(move $_a) -> [0: @done, 1: @block, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("block").block("$_a = move (($current as Some).0: &mut Block); $_b = &mut ((*$_a).2: Vec<Inst>); $_c = "
                        "&$staged; $_d = Closure { direct: copy _2, staged: move $_c }; $_e = "
                        "Vec::<Inst>::retain_mut::<Closure>(move $_b, move $_d) -> [return: @loop, unwind "
                        "continue];")
    p.at("done").block("_0 = const (); return;")
    complete(p)

    p = reader(text, STAGED)
    p.block("switchInt(copy ((*_2).0: u32)) -> [%regionA: @yes, %regionB: @yes, otherwise: @no];")
    p.at("no").block("$region = const false; goto -> @test;")
    p.at("yes").block("$region = const true; goto -> @test;")
    p.at("test").block("switchInt(move $region) -> [0: @skip, otherwise: @check];")
    p.at("check").normal("$direct = no_retag copy ((*_1).0: &Objects); $absolute = Addr::absolute_addr(copy _2)")
    p.block("$_a = &$absolute; _0 = Objects::contains::<Abs>(copy $direct, copy $_a) -> [return: @done, unwind "
            "continue];")
    p.at("skip").block("_0 = const false; goto -> @done;")
    p.at("done").block("return;")
    staged = complete(p)

    p = reader(text, EDIT)
    p.block("$_a = discriminant((*_2)); switchInt(move $_a) -> [3: @load, 4: @store, 5: @commit, otherwise: "
            "@other];")
    p.at("other").block("_0 = const %keepOther; goto -> @done;")
    p.at("store").block("$address = &mut (((*_2) as Store).0: Addr); goto -> @test;")
    p.at("load").block("$address = &mut (((*_2) as Load).1: Addr); goto -> @test;")
    p.at("commit").normal("$source = &mut (((*_2) as Commit).0: Addr); $dest = &mut (((*_2) as Commit).1: "
                          "Addr); $direct = no_retag copy ((*_1).0: &Objects); $_a = &(*$source); $key = "
                          "Addr::absolute_addr(move $_a)")
    p.normal("$_a = &$key; $chosen = Objects::contains::<Abs>(copy $direct, copy $_a)")
    p.block("switchInt(move $chosen) -> [0: @keep, otherwise: @_next];")
    p.normal("$_a = &(*$source); $lhs = Addr::absolute_addr(move $_a)")
    p.normal("$left = &$lhs; $_a = &(*$dest); $rhs = Addr::absolute_addr(move $_a)")
    p.normal("$_a = &$rhs; $same = <Abs as PartialEq>::%compare(move $left, move $_a)")
    p.block("switchInt(move $same) -> [0: @keep, otherwise: @_next];")
    p.normal("$_a = no_retag copy ((*_1).1: &Closure); $_b = &(*$source); $_c = (move $_b,); $from = <Closure "
             "as Fn<(&Addr,)>>::call(copy $_a, move $_c)")
    p.block("switchInt(move $from) -> [0: @checkDest, otherwise: @yes];")
    p.at("keep").block("$erase = const false; goto -> @decide;")
    p.at("yes").block("$erase = const true; goto -> @decide;")
    p.at("checkDest").block("$_a = no_retag copy ((*_1).1: &Closure); $_b = &(*$dest); $_c = (move $_b,); "
                            "$erase = <Closure as Fn<(&Addr,)>>::call(copy $_a, move $_c) -> [return: @decide, "
                            "unwind continue];")
    p.at("decide").block("_0 = Not(move $erase); goto -> @done;")
    p.at("test").normal("$_a = no_retag copy ((*_1).1: &Closure); $_b = &(*$address); $_c = (move $_b,); "
                        "$staged = <Closure as Fn<(&Addr,)>>::call(copy $_a, move $_c)")
    p.block("switchInt(move $staged) -> [0: @end, otherwise: @_next];")
    p.block("((*$address).0: u32) = const %writeTo; goto -> @end;")
    p.at("end").block("_0 = const %keepStore; goto -> @done;")
    p.at("done").block("return;")
    edit = complete(p)

    regions = {"0": "STABLE_REGION", "1": "WORKING_REGION", "2": "SPARSE_WORKING_REGION"}
    return (regions[staged["regionA"]], regions[staged["regionB"]],
            {"eq": "==", "ne": "!="}[edit["compare"]], edit["writeTo"],
            edit["keepStore"], edit["keepOther"])


def emit(rules):
    first, second, same, dst, keep, other = rules
    region = {"WORKING_REGION": "working", "SPARSE_WORKING_REGION": "sparse", "STABLE_REGION": "stable"}
    return f"""
namespace Optimizer.Projected.Lanes.Edit
inductive Region where
  | stable | working | sparse | rest
  deriving DecidableEq

def staged (r : Region) (chosen : Bool) :=
  (r == .{region[first]} || r == .{region[second]}) && chosen

def retain (a b : Nat) (chosen fromSrc toDst : Bool) :=
  !(chosen && a {same} b && (fromSrc || toDst))

def destination : Region := .{region[dst]}
def retainAccess : Bool := {keep}
def retainOther : Bool := {other}

theorem edit_dense : staged .working true = true := by decide
theorem edit_sparse : staged .sparse true = true := by decide
theorem edit_same : retain 0 0 true true false = false := by decide
theorem edit_region : destination = .stable := by decide
theorem edit_keep : retainAccess = true := by decide
theorem edit_other : retainOther = true := by decide
#print axioms edit_dense
#print axioms edit_sparse
#print axioms edit_same
#print axioms edit_region
#print axioms edit_keep
#print axioms edit_other
end Optimizer.Projected.Lanes.Edit
"""
