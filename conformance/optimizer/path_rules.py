"""SIR branch facts, alias polarity, invalidation and the selected edge argument."""

import re

from bypass_rules import B, R, CMP
from gvn_rules import OPS_IN_ORDER
from dce_rules import BRANCH, CALL, EDGE
from typed_rules import PathReader, blocks, check_inputs, closure_type, find, headers, match, unique

ALIAS = "path_facts::resolve_boolean_alias"
QUERY = "known_condition_truth_compact"
TRANSFER = "edge_added_facts"
METHOD = "path_facts::<impl "
CLOSURE = ">::survives::{closure#0}"
SELECT = "plan_path_conditioned_join_mux"
APPLY = "apply_controlled_join_mux_plans"
FULL = "optimizer::passes::control_flow::pass_branchify_mux::"
SET = f"std::collections::HashSet<{R}, BuildHasherDefault<FxHasher>>"
OPS = {"BitXor": "^", "BitAnd": "&", "BitOr": "|"}
SIDE = {"3": "yes", "4": "no"}


def from_source(function, one, path, joins):
    alias = function(path, "resolve_boolean_alias")
    seed = one(r"letmutinverted=(true|false);letmutseen=HashSet::default\(\);whileseen\.insert\(register\)", alias)
    one(re.escape("SIRInstruction::Unary(_,crate::ir::UnaryOp::Ident,source)"
                  "ifsame_width(&eu.register_map,register,*source)=>{register=*source;}"), alias)
    for op, tail in (("ToTwoState", ""), ("LogicNot", "inverted=!inverted;")):
        width = "same_width(&eu.register_map,register,*source)&&" if op == "ToTwoState" else ""
        one(re.escape(f"SIRInstruction::Unary(_,crate::ir::UnaryOp::{op},source)"
                      "if" + width + "allowed_conditions.is_none_or(|allowed|allowed.contains(source))=>{register=*source;"
                      + tail + "}"), alias)
    for name in ("predicate_key", "canonical_identity_register", "immediate_value"):
        one(re.escape("crate::ir::UnaryOp::Ident|crate::ir::UnaryOp::ToTwoState,source,)"
                      "ifsame_width(&eu.register_map,register,*source)=>"), function(path, name))
    incoming = function(path, "indexed_incoming_edges")
    entry = one(r"iftarget_id(==|!=)eu\.entry_block_id\{continue;\}", incoming)
    one(re.escape("SIRTerminator::Switch{..}=>{incoming[target].clear();break;}"), incoming)
    live = one(r"letstable=\|r\|definitions\.get\(r\)(==|!=)Some\(&target\);matchself\{"
               r"Self::Register\(r\)=>stable\(r\),Self::Predicate\(key\)=>\{stable\(&key\.lhs\)"
               r"&&match&key\.rhs\{PredicateRhs::Register\(r\)=>stable\(r\),PredicateRhs::Constant\(\.\.\)=>true,",
               re.sub(r"\s+", "", path.read_text()))
    yes, no = one(
        r"ifmatches!\(op,crate::ir::BinaryOp::Eq\|crate::ir::BinaryOp::EqWildcard"
        r"\|crate::ir::BinaryOp::Ne\|crate::ir::BinaryOp::NeWildcard\)=>\{"
        r"if!same_width\(&eu\.register_map,\*lhs,\*rhs\)\{returnNone;\}letkind=matchop\{"
        r"crate::ir::BinaryOp::Eq\|crate::ir::BinaryOp::EqWildcard=>\{PredicateKind::(\w+)\}"
        r"crate::ir::BinaryOp::Ne\|crate::ir::BinaryOp::NeWildcard=>\{PredicateKind::(\w+)\}"
        r"_=>unreachable!\(\),\};letlhs=canonical_identity_register\(eu,locations,\*lhs\);",
        function(path, "predicate_key"))
    seed_facts = function(path, "precompute_terminator")
    one(re.escape("letreg=allowed_conditions.is_none_or(|allowed|allowed.contains(cond)).then(||{"
                  "let(root,inverted)=resolve_boolean_alias(eu,def_locations,*cond,allowed_conditions);"
                  "(interner.intern(PathFactKey::Register(root)),inverted)});"
                  "letpred=ifallowed_conditions.is_none(){predicate_key(eu,def_locations,*cond)"
                  ".map(|(predicate,pred_inverted)|{(interner.intern(PathFactKey::Predicate(predicate)),pred_inverted,)})}"
                  "else{None};PrecomputedTerminator::Branch{true_target:true_block.0,false_target:false_block.0,reg,pred,}"), seed_facts)
    change = function(path, TRANSFER)
    root, test = one(
        r"letSome\(\(reg_id,reg_inverted\)\)=\*regelse\{returnSome\(\(0,\[\(0,false\);2\]\)\);\};"
        r"letmutout=\[\(reg_id,truth([\^&|])reg_inverted\),\(0,false\)\];"
        r"letlen=ifletSome\(\(pred_id,pred_inverted\)\)=\*pred\{out\[1\]=\(pred_id,truth([\^&|])pred_inverted\);"
        r"2\}else\{1\};Some\(\(len,out\)\)", change)
    known = function(path, QUERY)
    one(re.escape("ifsurvives(&PathFactKey::Register(root))&&letSome(id)=interner.lookup(&PathFactKey::Register(root))"
                  "&&letSome(value)=lookup_edge_fact(facts,added,id)"), known)
    one(re.escape("ifallowed_conditions.is_some(){returnNone;}"
                  "let(predicate,predicate_inverted)=predicate_key(eu,def_locations,condition)?;"
                  "letvalue=known_predicate_truth_compact(interner,facts,added,&predicate,survives)?;"), known)
    value = one(r"returnSome\(value([\^&|])inverted\);", known)
    pred = one(r"Some\(value([\^&|])predicate_inverted\)\}$", known)
    different = one(r"&&left_payload(==|!=)right_payload", function(path, "different_constants"))
    by_id = one(r"for&\(added_key,added_value\)inadded\{ifadded_key(==|!=)key\{returnSome\(added_value\);\}\}"
                r"lookup_sorted\(facts,key\)\}$", function(path, "lookup_edge_fact"))
    conflict = one(r"added\.iter\(\)\.any\(\|&\(key,value\)\|lookup_sorted\(facts,key\)"
                   r"\.is_some_and\(\|known\|known(==|!=)value\)\)\}$", function(path, "edge_has_contradiction"))
    selected = function(joins, SELECT)
    one(re.escape("letselect_true=cfg.path_facts.known_condition_on_edge(eu,def_locations,predecessor,join,"
                  "edge_truth,*condition,allowed_conditions,)?;"
                  "letselected_value=ifselect_true{true_val}else{false_val};"), selected)
    one(re.escape("incoming.push(ControlledIncomingEdge{predecessor,select_true,edge_truth,});"), selected)
    left, right = one(r"letvalue=ifedge\.select_true\{plan\.(true|false)_val\}else\{plan\.(true|false)_val\};"
                      r"append_controlled_edge_argument\(eu,edge\.predecessor,plan\.join,edge\.edge_truth,value,\);",
                      function(joins, APPLY, messages=("preflighted controlled predecessor must remain present",
                                                      "controlled join must remain present")))
    side = {"true": "yes", "false": "no"}
    return seed, entry, live, root, test, value, pred, different, side[left], side[right], yes, no, by_id, conflict


def aliases(text):
    g = blocks(text, ALIAS)
    seed = match(g["bb0"], "$inv = const %start; $set = <" + SET + " as Default>::default()" + CALL)
    step = match(g[seed["next"]], f"$s = &mut $set; $x = copy _3; $flag = std::collections::HashSet::<{R}, "
                 "BuildHasherDefault<FxHasher>>::insert(move $s, move $x)" + EDGE, set=seed["set"])
    loop = match(g[step["next"]], BRANCH, flag=step["flag"])
    match(g[loop["no"]], "$r = copy _3; $b = copy $inv; _0 = (move $r, move $b); drop($set)" + CALL,
          inv=seed["inv"], set=seed["set"])
    arms = match(find(g, "as Unary).1: celox_design::UnaryOp"),
                 "$op = discriminant((((*$v) as Unary).1: celox_design::UnaryOp)); "
                 "switchInt(move $op) -> [0: @id, 1: @convert, 6: @invert, otherwise: @stop];", stop=loop["no"])
    src = f"$p = &(((*$v) as Unary).2: {R}); $q = &$p; "
    width_test = (src +
                  f"$t = &((*_1).2: std::collections::HashMap<{R}, celox_sir::RegisterType, "
                  "std::hash::BuildHasherDefault<fxhash::FxHasher>>); $r = copy _3; $x = no_retag copy (*$q); "
                  "$a = copy (*$x); $flag = shared::same_width(copy $t, move $r, move $a)" + EDGE)
    width = match(g[arms["id"]], width_test, v=arms["v"])

    def advance(guard, extra=""):
        arm = match(g[guard["next"]], BRANCH, flag=guard["flag"], no=loop["no"])
        match(g[arm["yes"]], "$x = copy (*$p); _3 = move $x; " + extra + "goto -> @loop;",
              p=guard["p"], loop=seed["next"], inv=seed["inv"])

    advance(width)
    for n, key in enumerate(("convert", "invert")):
        name = ALIAS + f"::{{closure#{n}}}"
        label = arms[key]
        prefix, args = src, {"v": arms["v"]}
        if key == "convert":
            width = match(g[label], width_test, **args)
            label = match(g[width["next"]], BRANCH, flag=width["flag"], no=loop["no"])["yes"]
            prefix, args = "", {"q": width["q"]}
        call = match(g[label].replace(closure_type(text, name), "C"),
                     prefix + "$r = no_retag copy (*$q); $c = C { source: copy $r }; "
                     f"$flag = Option::<&{SET}>::is_none_or::<C>(copy _4, move $c)" + EDGE, **args)
        if key == "convert":
            call["p"] = width["p"]
        match(blocks(text, name)["bb0"], f"$s = no_retag copy (_1.0: &{R}); _0 = std::collections::HashSet::<"
              f"{R}, BuildHasherDefault<FxHasher>>::contains::<{R}>(copy _2, copy $s)" + CALL)
        advance(call, "$b = copy $inv; $inv = Not(move $b); " if key == "invert" else "")
    return seed["start"]


def stable_name(text):
    return unique((s[3:-1] for s in headers(text) if s.startswith("fn " + METHOD) and s.endswith(CLOSURE + "(")),
                  "PathFactKey::survives")


def invalidate(text):
    g = blocks(text, "indexed_incoming_edges")
    entry = match(find(g, f"= &((*_1).0: {B});"), "$i = copy (*$ptr); $p = &$i; "
                  f"$q = &((*_1).0: {B}); $flag = <{B} as PartialEq>::%op(move $p, move $q)" + EDGE)
    match(g[entry["next"]], BRANCH, flag=entry["flag"])
    match(find(g, ">::clear("), f"$t = Vec::<({B}, Option<bool>)>::clear(copy $p)" + EDGE)
    g = blocks(text, stable_name(text))
    get = match(g["bb0"].split("; ")[-1],
                f"$v = std::collections::HashMap::<{R}, {B}, BuildHasherDefault<FxHasher>>::get::<{R}>(copy $d, copy _2)"
                + CALL)
    live = match(g[get["next"]], f"$p = &$v; $i = no_retag copy ((*_1).1: &{B}); "
                 f"$s = Option::<&{B}>::Some(copy $i); $q = &$s; _0 = <Option<&{B}> as PartialEq>::%op(move $p, move $q)"
                 + CALL, v=get["v"])
    return CMP[entry["op"]], CMP[live["op"]]


KEY = "pass_branchify_mux::PathFactKey"
PRED = FULL + "PredicateKey"
BOOL_TRY = "$res = <Option<bool> as Try>::branch(move $val)" + EDGE


def precompute(text):
    name = "precompute_terminator"
    names = [name + f"::{{closure#{i}}}" for i in range(3)]
    types = {closure_type(text, fn): "C" + str(i) for i, fn in enumerate(names)}
    g = {k: re.sub(r"\{closure@[^}]+\}", lambda m: types[m[0]], v) for k, v in blocks(text, name).items()}
    p = PathReader(g)
    p.label = unique((k for k, v in g.items() if "is_none_or::<" in v), "allowed branch")
    target = f"({B}, std::vec::Vec<{R}>)"
    p.normal(f"$cond = &(((*$term) as Branch).0: {R}); $yes = &(((*$term) as Branch).1: {target}); "
             f"$no = &(((*$term) as Branch).2: {target}); $_test = C0 {{ cond: copy $cond }}; "
             f"$allowed = Option::<&{SET}>::is_none_or::<C0>(copy _4, move $_test)")
    p.normal("$_a = &_4; $_f = C1 { eu: copy _1, def_locations: copy _2, cond: copy $cond, "
             "allowed_conditions: move $_a, interner: copy _5 }; "
             "$reg = core::bool::<impl bool>::then::<(u32, bool), C1>(move $allowed, move $_f)")
    p.normal(f"$_a = &_4; $clear = Option::<&{SET}>::is_none(move $_a)")
    p.branch("skip", flag="clear")
    p.normal("$_x = copy (*$cond); $key = path_facts::predicate_key(copy _1, copy _2, move $_x)")
    p.normal("$_f = C2 { interner: copy _5 }; $pred = Option::<(pass_branchify_mux::PredicateKey, bool)>"
             "::map::<(u32, bool), C2>(move $key, move $_f)")
    p.bound["commit"] = p.label
    p.at("skip").block("$pred = Option::<(u32, bool)>::None; goto -> @commit;")
    p.at("commit").block(f"$_l = copy ((*$yes).0: {B}); $_r = copy ((*$no).0: {B}); $_p = copy $pred; "
                         "_0 = PrecomputedTerminator::Branch { true_target: move $_l, false_target: move $_r, "
                         "reg: copy $reg, pred: move $_p }; goto -> @end;")
    check, reg, pred = (PathReader(blocks(text, fn)) for fn in names)
    check.normal(f"$_x = no_retag copy (_1.0: &{R}); _0 = std::collections::HashSet::<{R}, "
                 f"BuildHasherDefault<FxHasher>>::contains::<{R}>(copy _2, copy $_x)").block("return;")
    hasher = "std::hash::BuildHasherDefault<fxhash::FxHasher>"
    interner = FULL + "path_facts::FactInterner"
    reg.normal("$_eu = no_retag copy (_1.0: &celox_sir::ExecutionUnit<celox_design::RegionedAbsoluteAddrBase<"
               f"celox_design::StateObjectId>>); $_defs = no_retag copy (_1.1: &std::collections::HashMap<{R}, "
               f"({B}, usize), {hasher}>); $_p = no_retag copy (_1.2: &{R}); $_x = copy (*$_p); "
               f"$_r = no_retag copy (_1.3: &std::option::Option<&std::collections::HashSet<{R}, {hasher}>>); "
               "$_a = copy (*$_r); $pair = path_facts::resolve_boolean_alias(copy $_eu, copy $_defs, move $_x, move $_a)")
    for reader, kind, slot, prefix in (
        (reg, "Register", 4, f"$_x = copy ($pair.0: {R}); $inv = copy ($pair.1: bool); "),
        (pred, "Predicate", 0, f"$_x = move (_2.0: {PRED}); $inv = copy (_2.1: bool); "),
    ):
        reader.normal(prefix + f"$_i = no_retag copy (_1.{slot}: &mut {interner}); $_k = {KEY}::{kind}(copy $_x); "
                      "$id = FactInterner::intern(copy $_i, move $_k)")
        reader.block("_0 = (move $id, copy $inv); return;")


def record(text):
    p = PathReader(blocks(text, TRANSFER))
    intro = "$_t = no_retag copy ($pair.0: &" + FULL + "path_facts::PrecomputedTerminator); "
    p.block("$pair = (copy _1, copy _3); " + intro + "$_d = discriminant((*$_t)); "
            "switchInt(move $_d) -> [1: @jump, 2: @_next, 0: @miss, otherwise: @bad];")
    p.block("$_d = discriminant(($pair.1: std::option::Option<bool>)); "
            "switchInt(move $_d) -> [1: @_next, 0: @miss, otherwise: @bad];")
    present = "((($pair.1: std::option::Option<bool>) as Some).0: bool)"
    fields = ""
    for i, name in enumerate(("left", "right", "reg", "pred")):
        ty = B if i < 2 else "std::option::Option<(u32, bool)>"
        fields += intro.replace("$_t", f"$_t{i}") + f"$X{name} = &(((*$_t{i}) as Branch).{i}: {ty}); ${name} = &$X{name}; "
    p.branch("checkFalse", prefix=fields + "$edge = &" + present + "; $_yes = copy (*$edge); ", flag="_yes")
    for side, no in (("left", "checkFalse"), ("right", "miss")):
        if side == "right":
            p.at("checkFalse").branch("_next", "miss", "$_b = copy (*$edge); ", "_b")
        p.normal(f"$_x = no_retag copy (*${side}); $_t = &_2; $_ok = <{B} as PartialEq>::eq(copy $_x, move $_t)")
        p.branch(no, "add", flag="_ok")
    p.at("add").block("$truth = copy " + present + "; $_d = discriminant((*$Xreg)); "
                      "switchInt(move $_d) -> [1: @_next, 0: @empty, otherwise: @bad];")

    def unpack(slot, tag):
        tup = "(((*$X" + slot + ") as Some).0: (u32, bool))"
        return (f"${slot}Id = copy ({tup}.0: u32); $_inv = copy ({tup}.1: bool); "
                f"${slot}Truth = %{tag}(copy $truth, copy $_inv); ")

    p.block(unpack("reg", "register") + "$_x = (copy $regId, move $regTruth); $_y = (const 0_u32, const false); "
            "$out = [move $_x, move $_y]; $_d = discriminant((*$Xpred)); "
            "switchInt(move $_d) -> [1: @_next, 0: @one, otherwise: @bad];")
    p.block(unpack("pred", "predicate") + "$idx = const 1_usize; $_fits = Lt(copy $idx, const 2_usize); "
            'assert(move $_fits, "index out of bounds: the length is {} but the index is {}", '
            'const 2_usize, copy $idx) -> [success: @_next, unwind continue];')
    p.block("$out[$idx] = (copy $predId, move $predTruth); $len = const 2_usize; goto -> @result;")
    p.at("one").block("$len = const 1_usize; goto -> @result;")
    ret = "_0 = Option::<(usize, [(u32, bool); 2])>::Some(move $_pair); goto -> @end;"
    p.at("result").block("$_l = copy $len; $_v = copy $out; $_pair = (move $_l, move $_v); " + ret)
    p.at("empty").block("$_z = (const 0_u32, const false); $_a = [move $_z; 2]; $_pair = (const 0_usize, move $_a); " + ret)
    return OPS[p.bound["register"]], OPS[p.bound["predicate"]]


def query(text):
    p = PathReader(blocks(text, QUERY))
    survives = "impl Fn(&PathFactKey) -> bool"
    p.call("$drop = const false; $drop = const true; $p = path_facts::resolve_boolean_alias(copy _1, copy _2, copy _6, copy _7)")
    p.call(f"$x = copy ($p.0: {R}); $inv = copy ($p.1: bool); $_s = &_8; $k = {KEY}::Register(copy $x); "
           f"$_r = &$k; $_a = (copy $_r,); $live = <{survives} as Fn<(&{KEY},)>>::call(move $_s, move $_a)")
    p.branch("stale", flag="live").call("drop($k)")
    p.call(f"$reg = {KEY}::Register(copy $x); $_r = &$reg; $id = FactInterner::lookup(copy _3, copy $_r)")
    p.option("id", "miss")
    p.call("$_id = copy (($id as Some).0: u32); $v = lookup_edge_fact(copy _4, copy _5, copy $_id)")
    p.option("v", "miss")
    p.call("$_v = copy (($v as Some).0: bool); $_b = %root(copy $_v, copy $inv); _0 = Option::<bool>::Some(move $_b); drop($reg)")
    fall = p.label
    p.at("miss").call("drop($reg)")
    p.bound["other"] = p.label
    p.at("stale").block("drop($k) -> [return: @other, unwind: @_cleanup];")
    p.at("other").call(f"$_a = &_7; $_restricted = Option::<&{SET}>::is_some(move $_a)")
    p.branch("_next", "disabled", flag="_restricted")
    p.call("$rule = path_facts::predicate_key(copy _1, copy _2, copy _6)")
    p.call("$res = <Option<(pass_branchify_mux::PredicateKey, bool)> as Try>::branch(move $rule)")
    p.block("$_d = discriminant($res); switchInt(move $_d) -> [0: @_next, 1: @none, otherwise: @bad];")
    p.call(f"$_pair = move (($res as Continue).0: ({PRED}, bool)); $key = copy ($_pair.0: {PRED}); "
           "$neg = copy ($_pair.1: bool); $_ref = &$key; $drop = const false; $_s = move _8; "
           f"$val = known_predicate_truth_compact::<{survives}>(copy _3, copy _4, copy _5, copy $_ref, move $_s)")
    p.call("$ok = <Option<bool> as Try>::branch(move $val)")
    p.block("$_d = discriminant($ok); switchInt(move $_d) -> [0: @_next, 1: @absent, otherwise: @bad];")
    p.call("$_v = copy (($ok as Continue).0: bool); $_b = %pred(copy $_v, copy $neg); _0 = Option::<bool>::Some(move $_b); drop($key)")
    p.at("disabled").block("_0 = Option::<bool>::None; goto -> @fall;", fall=fall)
    diff = match(find(blocks(text, "different_constants"), "<&Vec<u64> as PartialEq>"),
                 "$a = &$x; $b = &$y; _0 = <&Vec<u64> as PartialEq>::%op(move $a, move $b)" + CALL)
    check_inputs(text, "different_constants", left_payload=diff["x"], right_payload=diff["y"])
    return OPS[p.bound["root"]], OPS[p.bound["pred"]], CMP[diff["op"]]


def arguments(text):
    g = blocks(text, SELECT)
    check_inputs(text, SELECT, eu="_1", def_locations="_4", allowed_conditions="_10", join="_5")
    call = match(find(g, "PathFacts::known_condition_on_edge("), f"$p = &((*_2).2: {FULL}PathFacts); "
                 "$x = copy (*$cond); $val = PathFacts::known_condition_on_edge(move $p, copy _1, copy _4, "
                 "copy $src, copy _5, copy $truth, move $x, copy _10)" + EDGE)
    check_inputs(text, SELECT, predecessor=call["src"], edge_truth=call["truth"], condition=call["cond"])
    ok = match(g[call["next"]], BOOL_TRY, val=call["val"])
    select = match(find(g, "as Continue).0: bool"),
                   "$b = copy (($res as Continue).0: bool); switchInt(copy $b) -> [0: @no, otherwise: @yes];",
                   res=ok["res"])
    check_inputs(text, SELECT, select_true=select["b"])
    edge = "pass_branchify_mux::ControlledIncomingEdge"
    match(find(g, "select_true: "), "$a = &mut $list; $e = " + edge +
          " { predecessor: copy $i, select_true: copy $b, edge_truth: copy $truth }; "
          f"$out = Vec::<{edge}>::push(move $a, move $e)" + EDGE, b=select["b"], i=call["src"], truth=call["truth"])

    g = blocks(text, APPLY)
    branch = match(find(g, "as Some).0: " + FULL + "ControlledIncomingEdge"),
                   "$e = copy (($item as Some).0: " + FULL + "ControlledIncomingEdge); $flag = copy ($e.1: bool); "
                   + BRANCH)
    pick = f"$out = copy ($plan.%field: {R}); goto -> @done;"
    yes = match(g[branch["yes"]], pick)
    no = match(g[branch["no"]], pick, plan=yes["plan"], out=yes["out"], done=yes["done"])
    match(g[yes["done"]], f"$i = copy ($e.0: {B}); $j = copy ($plan.0: {B}); "
          "$t = copy ($e.2: std::option::Option<bool>); $r = copy $out; "
          "$o = append_controlled_edge_argument(copy _1, move $i, move $j, move $t, move $r)" + EDGE,
          plan=yes["plan"], e=branch["e"], out=yes["out"])
    return SIDE[yes["field"]], SIDE[no["field"]]


PREDICATE = "path_facts::predicate_key"


def comparison(text):
    g = blocks(text, PREDICATE)
    eq, ne, wild_eq, wild_ne = (OPS_IN_ORDER.index(op) for op in ("Eq", "Ne", "EqWildcard", "NeWildcard"))

    def switch(yes, no, other):
        return ("$disc = discriminant((*$ptr)); switchInt(move $disc) -> "
                f"[{eq}: @{yes}, {ne}: @{no}, {wild_eq}: @{yes}, {wild_ne}: @{no}, otherwise: @{other}];")

    binary = match(find(g, "as Binary).2: celox_design::BinaryOp"),
                   f"$x = &(((*$v) as Binary).1: {R}); $a = &$x; "
                   "$op = &(((*$v) as Binary).2: celox_design::BinaryOp); $b = &$op; "
                   f"$y = &(((*$v) as Binary).3: {R}); $c = &$y; $ptr = no_retag copy (*$b); "
                   + switch("ok", "ok", "bad"))
    next_block = match(g[binary["ok"]], "$flag = const true; goto -> @join;")
    match(g[binary["bad"]], "$flag = const false; goto -> @join;", **next_block)
    test = match(g[next_block["join"]], BRANCH, flag=next_block["flag"])
    width = match(g[test["yes"]], f"$t = &((*_1).2: std::collections::HashMap<{R}, celox_sir::RegisterType, "
                  "std::hash::BuildHasherDefault<fxhash::FxHasher>>); $l = copy (*$x); $r = copy (*$y); "
                  "$flag = shared::same_width(copy $t, move $l, move $r)" + EDGE, x=binary["x"], y=binary["y"])
    valid = match(g[width["next"]], BRANCH, flag=width["flag"])
    match(g[valid["no"]], "_0 = Option::<(pass_branchify_mux::PredicateKey, bool)>::None; goto -> @end;")
    which = match(g[valid["yes"]], switch("equal", "different", "invalid"), ptr=binary["op"])
    arm = "$tag = pass_branchify_mux::PredicateKind::%kind; goto -> @next;"
    yes = match(g[which["equal"]], arm)
    no = match(g[which["different"]], arm, tag=yes["tag"], next=yes["next"])
    lhs = match(g[yes["next"]], "$r = copy (*$x); $left = canonical_identity_register(copy _1, copy _2, move $r)"
                + EDGE, x=binary["x"])
    match(find(g, "PredicateKey { lhs:"),
          "$t = copy $tag; $b = move $rhs; $k = pass_branchify_mux::PredicateKey "
          "{ lhs: copy $left, kind: move $t, rhs: move $b }; $i = copy _4; $p = (move $k, move $i); "
          "_0 = Option::<(pass_branchify_mux::PredicateKey, bool)>::Some(move $p); goto -> @end;",
          tag=yes["tag"], left=lhs["left"])
    return yes["kind"], no["kind"]


def compact(text):
    p = PathReader(blocks(text, "lookup_edge_fact"))
    p.normal("$it = <&[(u32, bool)] as IntoIterator>::into_iter(copy _2)")
    p.block("$walk = move $it; goto -> @loop;")
    p.at("loop").normal("$_i = &mut $walk; $item = <std::slice::Iter<'_, (u32, bool)> as Iterator>::next(copy $_i)")
    p.block("$_d = discriminant($item); switchInt(move $_d) -> [0: @miss, 1: @_next, otherwise: @bad];")
    p.branch("loop", prefix="$_p = no_retag copy (($item as Some).0: &(u32, bool)); $_i = copy ((*$_p).0: u32); "
             "$_q = no_retag copy (($item as Some).0: &(u32, bool)); $v = copy ((*$_q).1: bool); "
             "$_b = %cmp(copy $_i, copy _3); ", flag="_b")
    p.block("_0 = Option::<bool>::Some(copy $v); goto -> @end;")
    p.at("miss").block("_0 = lookup_sorted(copy _1, copy _3) -> [return: @end, unwind continue];")
    p.at("end").block("return;")
    name = "edge_has_contradiction::{closure#0}"
    predicate = name + "::{closure#0}"
    clo = closure_type(text, predicate)
    q = PathReader(blocks(text, name))
    q.normal("$_k = copy ((*_2).0: u32); $v = copy ((*_2).1: bool); $_t = no_retag copy ((*_1).0: &[(u32, bool)]); "
             "$prior = lookup_sorted(copy $_t, copy $_k)")
    q.normal("$_r = &$v; $_c = " + clo + " { value: move $_r }; _0 = Option::<bool>::is_some_and::<" + clo + ">(move $prior, move $_c)", crates="@crates")
    q.block("return;")
    check = match(blocks(text, predicate)["bb0"],
                  "$r = no_retag copy (_1.0: &bool); $v = copy (*$r); _0 = %cmp(copy _2, move $v); return;")
    return CMP[p.bound["cmp"].lower()], CMP[check["cmp"].lower()]


def from_mir(text):
    precompute(text)
    return (aliases(text), *invalidate(text), *record(text), *query(text), *arguments(text), *comparison(text), *compact(text))


def emit(rules):
    seed, entry, live, root, test, value, pred, diff, left, right, eq, ne, by_id, conflict = rules
    negate = {"Equal": "false", "NotEqual": "true"}
    return f"""
namespace Optimizer.Projected

def pathSeed : Bool := {seed}
def pathEntry (pc start : Nat) := pc {entry} start
def pathSurvives (same : Bool) := same {live} true
def pathRecord (edge inv : Bool) := edge {root*2} inv
def pathPredicate (edge inv : Bool) := edge {test*2} inv
def pathRead (known inv : Bool) := known {value*2} inv
def pathQuery (known inv : Bool) := known {pred*2} inv
def pathDiff (x y : Nat) := x {diff} y
def pathArg (selected : Bool) (yes no : Nat) := if selected then {left} else {right}

def pathId (added key : Nat) := added {by_id} key
def pathConflict (known value : Bool) := known {conflict} value

def pathKind : Opcode → Option Bool
  | .Eq | .EqWildcard => some {negate[eq]}
  | .Ne | .NeWildcard => some {negate[ne]}
  | _ => none

theorem path_kind (op) : pathKind op = (match op with
    | .Eq | .EqWildcard => some false
    | .Ne | .NeWildcard => some true
    | _ => none) := by cases op <;> rfl

theorem path_seed : pathSeed = false := by rfl
theorem path_entry (pc start) : pathEntry pc start = (pc == start) := by rfl
theorem path_survives (same) : pathSurvives same = !same := by cases same <;> rfl
theorem path_record (v i) : pathRecord v i = (v ^^ i) := by rfl
theorem path_predicate (v i) : pathPredicate v i = (v ^^ i) := by rfl
theorem path_read (v i) : pathRead v i = (v ^^ i) := by rfl
theorem path_query (v i) : pathQuery v i = (v ^^ i) := by rfl
theorem path_diff (x y) : pathDiff x y = (x != y) := by rfl
theorem path_arg (v y n) : pathArg v y n = (if v then y else n) := by rfl

theorem path_id (i j) : pathId i j = (i == j) := by rfl
theorem path_conflict (a b) : pathConflict a b = (a != b) := by rfl

#print axioms path_id
#print axioms path_conflict
#print axioms path_kind
#print axioms path_seed
#print axioms path_entry
#print axioms path_survives
#print axioms path_record
#print axioms path_predicate
#print axioms path_read
#print axioms path_query
#print axioms path_diff
#print axioms path_arg
end Optimizer.Projected
"""
