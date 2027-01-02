"""Read event-tail canonicalization and the no-optimization route."""

import re

from typed_rules import PathReader, blocks

MOVE = "move_sparse_commits_to_event_tail"
RETAIN = MOVE + "::{closure#0}"
REQUIRED = "canonicalize_required"
RUN = "run_passes"


def function(one, path, name):
    text = one(rf"(?ms)^(?:pub\((?:super|crate)\)\s+)?fn\s+{name}\b.*?^\}}", path.read_text())
    return re.sub(r"\s+", "", re.sub(r"//[^\n]*", "", text))


def from_source(_function, one, runner, pipeline):
    def read(path, name, expected, **fields):
        pattern = re.escape(re.sub(r"\s+", "", expected))
        for key, capture in fields.items():
            pattern = pattern.replace(key, capture)
        return one("^" + pattern + "$", function(one, path, name))

    test, src, dst, yes, no, key, block, entry = read(runner, MOVE, """
        fn move_sparse_commits_to_event_tail<'a>(
            groups: impl IntoIterator<Item = (&'a AbsoluteAddr, &'a mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>, ), >,
        ) {
            for (_, units) in groups {
                if units.len() TEST 1 {continue;}
                let mut commits = Vec::new();
                for unit in units.iter_mut() {
                    for block in unit.blocks.values_mut() {
                        block.instructions.retain(|inst| {
                            if matches!(inst, SIRInstruction::Commit(src, dst, ..)
                                if src.region SRC SPARSE_WORKING_REGION && dst.region DST STABLE_REGION) {
                                commits.push(inst.clone());
                                YES
                            } else {NO}
                        });
                    }
                }
                if commits.is_empty() {continue;}
                let mut blocks = crate::HashMap::default();
                blocks.insert(BlockId(KEY), BasicBlock {
                    id: BlockId(BLOCK), params: Vec::new(), instructions: commits,
                    terminator: SIRTerminator::Return,
                },);
                units.push(ExecutionUnit {
                    blocks, entry_block_id: BlockId(START), register_map: crate::HashMap::default(),
                });
            }
        }
    """, TEST=r"([<>]=?)", SRC="([!=]=)", DST="([!=]=)", YES="(true|false)", NO="(true|false)",
         KEY=r"(\d+)", BLOCK=r"(\d+)", START=r"(\d+)")
    first, second = read(runner, REQUIRED, """
        pub(super) fn canonicalize_required(program: &mut OptimizationContext<'_>) {
            move_sparse_commits_to_event_tail(program.sir.updates.groups_mut(celox_sir::UpdateEntry::FIRST),);
            move_sparse_commits_to_event_tail(program.sir.updates.groups_mut(celox_sir::UpdateEntry::SECOND),);
        }
    """, FIRST=r"(\w+)", SECOND=r"(\w+)")
    read(pipeline, "run", """
        pub(crate) fn run(program: &mut OptimizationContext<'_>, options: &PassOptions) {
            debug_assert!(program.sir.calls_summarized(), "the program's call effects are stale");
            run_passes(program, options);
            program.sir.summarize_calls();
        }
    """)
    disabled = read(pipeline, RUN, """
        fn run_passes(program: &mut OptimizationContext<'_>, options: &PassOptions) {
            if NEG options.optimize_options.any_enabled() {
                runner::canonicalize_required(program);
                return;
            }
            runner::optimize_with_options(program, options.max_inflight_loads, options.four_state,
                &options.optimize_options, options.preserve_element_storage_layout,);
        }
    """, NEG="(!?)")
    return test, src, dst, yes, no, key, block, entry, first, second, bool(disabled)


def reader(text, name):
    def rename(line):
        for full, short in (
            ("celox_design::", ""),
            ("celox_sir::", ""),
            ("std::collections::", ""),
            ("std::vec::", ""),
            ("std::hash::", ""),
            ("fxhash::", ""),
            ("RegionedAbsoluteAddrBase<StateObjectId>", "Addr"),
            ("AbsoluteAddrBase<StateObjectId>", "Abs"),
            ("BuildHasherDefault<FxHasher>", "H"),
            ("ExecutionUnit<Addr>", "EU"),
            ("BasicBlock<Addr>", "Block"),
            ("SIRInstruction<Addr>", "Inst"),
            ("{closure@UpdateEntry::groups_mut<Abs, Addr>::{closure#0}}", "Filter"),
        ):
            line = line.replace(full, short)
        return re.sub(r"\{closure@crates/celox-sir-opt/src/optimizer/pipeline/runner\.rs:\d+:\d+: \d+:\d+\}", "Keep", line)

    return PathReader({k: rename(v) for k, v in blocks(text, name).items()})


def done(p):
    if p.seen != p.graph.keys():
        raise ValueError("unmatched event canonicalization block")
    return p.bound


def traversal(text):
    p = reader(text, MOVE)
    p.normal("$ownsCommits = const false; $ownsBlocks = const false; $outer = <impl IntoIterator<Item = (&'a "
             "AbsoluteAddr, &'a mut Vec<ExecutionUnit<RegionedAbsoluteAddr>>)> as IntoIterator>::into_iter(copy "
             "_1)")
    p.block("$groups = move $outer; goto -> @groupsLoop;")
    p.at("groupsLoop").call("$_a = &mut $groups; $item = <<impl IntoIterator<Item = (&'a AbsoluteAddr, &'a mut "
                            "Vec<ExecutionUnit<RegionedAbsoluteAddr>>)> as IntoIterator>::IntoIter as "
                            "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($item); switchInt(move $_a) -> [0: @end, 1: @group, otherwise: @impossible];")
    p.at("impossible").block("unreachable;")
    p.at("group").call("$units = move ((($item as Some).0: (&Abs, &mut Vec<EU>)).1: &mut Vec<EU>); $_a = "
                       "&(*$units); $count = Vec::<EU>::len(move $_a)")
    p.block("$_a = %test(move $count, const 1_usize); switchInt(move $_a) -> [0: @_next, otherwise: "
            "@groupsLoop];")
    p.call("$commits = Vec::<Inst>::new()")
    p.call("$ownsCommits = const true; $slice = <Vec<EU> as DerefMut>::deref_mut(copy $units)")
    p.call("$refs = core::slice::<impl [EU]>::iter_mut(copy $slice)")
    p.call("$iter = <std::slice::IterMut<'_, EU> as IntoIterator>::into_iter(move $refs)")
    p.block("$cursor = move $iter; goto -> @unitLoop;")
    p.at("end").normal("_0 = const (); drop($groups)")
    p.block("return;")

    # Scan each unit and every block in this group.
    p.at("unitLoop").call("$_a = &mut $cursor; $next = <std::slice::IterMut<'_, EU> as Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($next); switchInt(move $_a) -> [0: @done, 1: @unit, otherwise: @impossible];")
    p.at("unit").call("$_a = move (($next as Some).0: &mut EU); $_b = &mut ((*$_a).1: HashMap<BlockId, Block, "
                      "H>); $values = HashMap::<BlockId, Block, H>::values_mut(move $_b)")
    p.call("$blocks = <hash_map::ValuesMut<'_, BlockId, Block> as IntoIterator>::into_iter(move $values)")
    p.block("$scan = move $blocks; goto -> @blockLoop;")
    p.at("done").call("$_a = &$commits; $empty = Vec::<Inst>::is_empty(move $_a)")
    p.block("switchInt(move $empty) -> [0: @append, otherwise: @skip];")
    p.at("blockLoop").call("$_a = &mut $scan; $entry = <hash_map::ValuesMut<'_, BlockId, Block> as "
                           "Iterator>::next(copy $_a)")
    p.block("$_a = discriminant($entry); switchInt(move $_a) -> [0: @unitLoop, 1: @retain, otherwise: "
            "@impossible];")
    p.at("retain").call("$_a = move (($entry as Some).0: &mut Block); $_b = &mut ((*$_a).2: Vec<Inst>); $_c = "
                        "&mut $commits; $_d = Keep { commits: move $_c }; $_e = "
                        "Vec::<Inst>::retain::<Keep>(move $_b, move $_d)")
    p.block("goto -> @blockLoop;")
    p.at("skip").call("drop($commits)")
    p.block("$ownsCommits = const false; goto -> @groupsLoop;")

    # Only a nonempty buffer creates the final unit.
    p.at("append").call("$blockMap = <HashMap<BlockId, Block, H> as Default>::default()")
    p.call("$ownsBlocks = const true; $mapRef = &mut $blockMap; $key = BlockId(const %keyId); $id = "
           "BlockId(const %blockId); $params = Vec::<RegisterId>::new()")
    p.call("$ownsCommits = const false; $_a = move $commits; $_b = SIRTerminator::Return; $_c = "
           "BasicBlock::<Addr> { id: move $id, params: move $params, instructions: move $_a, terminator: move "
           "$_b }; $prior = HashMap::<BlockId, Block, H>::insert(move $mapRef, move $key, move $_c)")
    p.call("drop($prior)")
    p.call("$ownsBlocks = const false; $body = move $blockMap; $start = BlockId(const %entryId); $types = "
           "<HashMap<RegisterId, RegisterType, H> as Default>::default()")
    p.call("$_a = ExecutionUnit::<Addr> { entry_block_id: move $start, blocks: move $body, register_map: move "
           "$types }; $_b = Vec::<EU>::push(copy $units, move $_a)")
    p.block("$ownsBlocks = const false; $ownsCommits = const false; goto -> @groupsLoop;")
    return done(p)


def selection(text):
    p = reader(text, RETAIN)
    p.block("$_a = discriminant((*_2)); switchInt(move $_a) -> [5: @_next, otherwise: @other];")
    p.block("$_a = &(((*_2) as Commit).0: Addr); $_b = &$_a; $_c = &(((*_2) as Commit).1: Addr); $dst = &$_c; "
            "$_d = no_retag copy (*$_b); $_e = copy ((*$_d).0: u32); $_f = %srcEq(move $_e, const "
            "SPARSE_WORKING_REGION); switchInt(move $_f) -> [0: @other, otherwise: @_next];")
    p.block("$_a = no_retag copy (*$dst); $_b = copy ((*$_a).0: u32); $_c = %dstEq(move $_b, const "
            "STABLE_REGION); switchInt(move $_c) -> [0: @other, otherwise: @_next];")
    p.block("$take = const true; goto -> @marked;")
    p.at("other").block("$take = const false; goto -> @marked;")
    p.at("marked").block("switchInt(move $take) -> [0: @leave, otherwise: @move];")
    p.at("move").normal("$buffer = no_retag copy ((*_1).0: &mut Vec<Inst>); $copy = <Inst as Clone>::clone(copy "
                        "_2)")
    p.normal("$_a = Vec::<Inst>::push(copy $buffer, move $copy)")
    p.block("_0 = const %retainMatch; goto -> @finish;")
    p.at("leave").block("_0 = const %retainOther; goto -> @finish;")
    p.at("finish").block("return;")
    return done(p)


def from_mir(text):
    moved = traversal(text)
    guard = selection(text)
    p = reader(text, REQUIRED)
    p.normal("$_a = no_retag copy ((*_1).0: &mut SirProgram<Abs, Addr>); $_b = &mut ((*$_a).0: "
             "StateUpdates<Abs, Addr>); $_c = %one; $first = StateUpdates::<Abs, Addr>::groups_mut(move $_b, "
             "move $_c)")
    p.normal("$_a = move_sparse_commits_to_event_tail::<'_, FilterMap<hash_map::IterMut<'_, Abs, "
             "EventEntries<Vec<EU>>>, Filter>>(move $first)")
    p.normal("$_a = no_retag copy ((*_1).0: &mut SirProgram<Abs, Addr>); $_b = &mut ((*$_a).0: "
             "StateUpdates<Abs, Addr>); $_c = %two; $second = StateUpdates::<Abs, Addr>::groups_mut(move $_b, "
             "move $_c)")
    p.normal("$_a = move_sparse_commits_to_event_tail::<'_, FilterMap<hash_map::IterMut<'_, Abs, "
             "EventEntries<Vec<EU>>>, Filter>>(move $second)")
    p.block("_0 = const (); return;")
    events = done(p)
    p = reader(text, "pipeline::run")
    p.normal("$_a = no_retag copy ((*_1).0: &mut SirProgram<Abs, Addr>); $_b = &(*$_a); $summaryCheck = "
             "calls::<impl SirProgram<Abs, Addr>>::calls_summarized(move $_b)")
    p.block("switchInt(move $summaryCheck) -> [0: @stale, otherwise: @run];")
    p.at("stale").normal("$message = Arguments::<'_>::from_str(const \"the program's call effects are stale\")")
    p.block("$_a = panic_fmt(move $message) -> unwind continue;")
    p.at("run").normal("$_a = run_passes(copy _1, copy _2)")
    p.normal("$_a = no_retag copy ((*_1).0: &mut SirProgram<Abs, Addr>); $_b = calls::<impl SirProgram<Abs, "
             "Addr>>::summarize_calls(copy $_a)")
    p.block("_0 = const (); return;")
    done(p)
    p = reader(text, RUN)
    p.normal("$_a = &((*_2).2: policy::OptimizeOptions); $enabled = OptimizeOptions::any_enabled(move $_a)")
    p.block("switchInt(move $enabled) -> [0: @no, otherwise: @yes];")
    disabled = "canonicalize_required(" in p.graph[p.bound["no"]]
    p.at("yes" if disabled else "no").normal("$_a = copy ((*_2).0: usize); $_b = copy ((*_2).1: bool); $_c = &((*_2).2: "
                          "policy::OptimizeOptions); $_d = copy ((*_2).3: bool); $_e = "
                          "optimize_with_options(copy _1, move $_a, move $_b, copy $_c, move $_d)")
    p.block("_0 = const (); goto -> @done;")
    p.at("no" if disabled else "yes").normal("$_a = canonicalize_required(copy _1)")
    p.block("_0 = const (); goto -> @done;")
    p.at("done").block("return;")
    done(p)
    cmp = {"Lt": "<", "Le": "<=", "Gt": ">", "Ge": ">="}
    eq = {"Eq": "==", "Ne": "!="}
    ids = [re.fullmatch(r"(\d+)_usize", moved[x])[1] for x in ("keyId", "blockId", "entryId")]
    return (cmp[moved["test"]], eq[guard["srcEq"]], eq[guard["dstEq"]],
            guard["retainMatch"], guard["retainOther"], *ids, events["one"], events["two"], disabled)


def emit(data):
    test, src, dst, yes, no, key, block, entry, first, second, disabled = data
    cmp = {"<=": "≤", "<": "<", ">": ">", ">=": "≥"}[test]
    eq = {"==": "same", "!=": "!same"}
    check = "enabled" if not disabled else "!enabled"
    event = {"Transition": "transition", "FromInputs": "fromInputs",
             "Sample": "sample", "Publish": "publish"}
    return f"""
namespace Optimizer.Projected.Sparse

inductive Entry where
  | transition | fromInputs | sample | publish
  deriving DecidableEq

def skip (n : Nat) := decide (n {cmp} 1)
def source (same : Bool) := {eq[src]}
def destination (same : Bool) := {eq[dst]}
def retain (selected : Bool) := if selected then {yes} else {no}
def selected (sparse stable : Bool) := source sparse && destination stable
def blockKey : Nat := {key}
def blockId : Nat := {block}
def start : Nat := {entry}
def first := Entry.{event[first]}
def second := Entry.{event[second]}
def requiredOnly (enabled : Bool) := {check}

theorem sparse_single (n : Nat) : skip n = decide (n ≤ 1) := by rfl
theorem sparse_src (b : Bool) : source b = b := by rfl
theorem sparse_dst (b : Bool) : destination b = b := by rfl
theorem sparse_remove : retain true = false := by rfl
theorem sparse_keep : retain false = true := by rfl
theorem sparse_block : blockKey = 0 := by rfl
theorem sparse_name : blockId = 0 := by rfl
theorem sparse_entry : start = 0 := by rfl
theorem sparse_transition : first = Entry.transition := by rfl
theorem sparse_fromInputs : second = Entry.fromInputs := by rfl
theorem sparse_disabled (enabled : Bool) : requiredOnly enabled = !enabled := by rfl

#print axioms sparse_single
#print axioms sparse_src
#print axioms sparse_dst
#print axioms sparse_remove
#print axioms sparse_keep
#print axioms sparse_block
#print axioms sparse_name
#print axioms sparse_entry
#print axioms sparse_transition
#print axioms sparse_fromInputs
#print axioms sparse_disabled
end Optimizer.Projected.Sparse
"""
