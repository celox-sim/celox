"""Exhaustive x86 scalar VReg visitors, including nested instruction variants.

The enum declarations determine the scalar fields for each concrete form.
Use declaration order for operands. Definitions are named dst except for
the scratch register of a flag publication.
Independently decode reads, mutable destination borrows and conditional writes
from the source match arms and from rustc's discriminant and field projections.
"""

from dataclasses import dataclass
import re

from dce_rules import BRANCH, CALL
from typed_rules import blocks, headers, match, unique

NESTED = {"X86SimdInst", "BranchPredicate", "PackedLaneCompareRhs"}
OTHER = {
    "u8", "u16", "u32", "u64", "i32", "i64", "usize", "bool",
    "celox_sir::FloatUnaryOp", "celox_sir::FloatBinaryOp", "celox_sir::FloatPrecision",
    "OpSize", "CmpKind", "BaseReg", "ConstantTableId", "Option<MemoryAliasRange>",
    "BlockId", "Box<[BlockId]>", "X86VecReg", "Option<X86VecReg>", "X86SimdBinaryOp",
}
ARITY = ("none", "one", "two", "three", "four", "five")
REG = "native::mir::VReg"
METHODS = ("def", "def_mut", "uses", "rewrite_use")


def clean(code):
    return re.sub(r"//[^\n]*|\s+", "", code)


def enum(text, name):
    code = clean(unique(re.findall(rf"(?ms)^pub enum {name} \{{(.*?)^}}", text), name))
    while code:
        hit = re.match(r"(\w+)(?:\{([^{}]*)\}|\((\w+)\))?,", code)
        if not hit:
            raise ValueError(f"unsupported fields in {name} at {code[:80]}")
        kind, named, single = hit.groups()
        fields = [("value", single)] if single else []
        if named:
            # The publishing pseudo has two optional operand trees. Validate
            # the complete declaration before interpreting its tagged forms.
            if name == "MInst" and kind == "BranchlessFlagPublish":
                shape = ("cond:Option<VReg>,predicate:Option<BranchPredicate>,invert:bool,"
                         "scratch:VReg,targets:Box<[(i32,OpSize)]>,")
                if named != shape:
                    raise ValueError("changed flag publication layout")
                yield kind, [("cond", "Option<VReg>"), ("predicate", "Option<BranchPredicate>"),
                             ("invert", "bool"), ("scratch", "VReg"), ("targets", "Box<[(i32,OpSize)]>")]
                code = code[hit.end():]
                continue
            fields = [tuple(slot.split(":", 1)) for slot in named.rstrip(",").split(",")]
        if any(ty not in OTHER | NESTED | {"VReg"} for _, ty in fields):
            raise ValueError(f"unclassified {kind} field in {fields}")
        yield kind, fields
        code = code[hit.end():]


@dataclass(frozen=True)
class Case:
    name: str
    tag: int
    sub: str
    index: int | None
    root: str
    fields: tuple

    @property
    def label(self):
        return self.name + self.sub

    def slot(self, name):
        return unique((i for i, (key, _) in enumerate(self.fields) if key == name), f"{self.label}.{name}")


def places(parent, name, fields):
    for i, (key, ty) in enumerate(fields):
        place = f"(({parent} as {name}).{i}: native::mir::{ty})"
        if ty == "VReg" or ty in NESTED:
            yield key, ty, place


PUBLISH = "BranchlessFlagPublish"
PREDICATE = "native::mir::BranchPredicate"


def optional(index, ty):
    return f"(((*_1) as {PUBLISH}).{index}: std::option::Option<{ty}>)"


def payload(place, ty):
    return f"(({place} as Some).0: {ty})"


def publications(text, tag):
    # OPCODE.FLAG_CONDITION admits exactly one of these inputs. Both
    # variants also define the scratch used by the machine emission.
    scratch = ("dst", f"(((*_1) as {PUBLISH}).3: {REG})")
    cond = optional(0, REG)
    yield Case(PUBLISH, tag, "Condition", None, cond, (("c", payload(cond, REG)), scratch))
    root = payload(optional(1, PREDICATE), PREDICATE)
    for index, (sub, child) in enumerate(enum(text, "BranchPredicate")):
        leaves = list(places(root, sub, child))
        if any(t != "VReg" for _, t, _ in leaves):
            raise ValueError(f"unexpected nesting under {PUBLISH}")
        inputs = tuple((key, place) for key, _, place in leaves)
        yield Case(PUBLISH, tag, sub, index, root, (*inputs, scratch))


def layout(text):
    result = []
    for tag, (name, fields) in enumerate(enum(text, "MInst")):
        if name == PUBLISH:
            result.extend(publications(text, tag))
            continue
        all_fields = list(places("(*_1)", name, fields))
        operands = tuple((key, place) for key, ty, place in all_fields if ty == "VReg")
        nested = [(ty, p) for _, ty, p in all_fields if ty in NESTED]
        if not nested:
            result.append(Case(name, tag, "", None, "", operands))
            continue
        ty, root = unique(nested, f"nested type in {name}")
        for index, (sub, child) in enumerate(enum(text, ty)):
            leaves = list(places(root, sub, child))
            if any(t != "VReg" for _, t, _ in leaves):
                raise ValueError(f"unexpected nesting under {name}")
            extra = tuple((key, p) for key, _, p in leaves)
            result.append(Case(name, tag, sub, index, root, operands + extra))
    return result


def method_source(text, method):
    body = clean(unique(re.findall(
        rf"(?ms)^    pub fn {method}\(&(?:mut )?self[^{{]*\{{\s*match self \{{(.*?)^        }}\n    }}",
        text), method))
    # Normalize the nested match in rewrite_use to the direct patterns of uses.
    if method == "uses":
        # An or-pattern can share a binding inside the predicate field.
        def expand(hit):
            return "|".join(f"MInst::BranchPred{{predicate:{item},..}}" for item in hit[1].split("|"))
        body = re.sub(r"MInst::BranchPred\{predicate:((?:BranchPredicate::\w+\{[^{}]+\}\|?)+),\.\.\}", expand, body)
    if method == "rewrite_use":
        nested = unique(re.findall(r"MInst::BranchPred\{predicate,\.\.\}=>matchpredicate\{(.*?)\},MInst::BranchlessFlagPublish", body),
                        "branch predicate rewrite")
        arm = r"BranchPredicate::(\w+\{[^{}]+\})(?=\||=>)"
        flat = re.sub(arm, r"MInst::BranchPred{predicate:BranchPredicate::\1,..}", nested)
        body = body.replace("MInst::BranchPred{predicate,..}=>matchpredicate{" + nested + "},", flat)
    return body


def publication_arms(body, method):
    """Reduce the two optional visitors to one arm per legal form."""
    if method == "uses":
        head = r"ifletSome\(c\)=cond\{(Uses::\w+\([^()]*\))\}else\{matchpredicate\{(.*)\}\}"
        found = re.fullmatch(head, body)
        if not found:
            raise ValueError("unrecognized flag uses")
        choices = re.sub(r"Some\((BranchPredicate::[^()]+?),?\)(?:\|None)?=>", r"\1=>", found[2])
        cond = found[1]
    else:
        head = (r"ifletSome\(c\)=cond&&(\*c==old)\{(\*c=\w+;)\}"
                r"ifletSome\(pred\)=predicate\{matchpred\{(.*)\}\}")
        found = re.fullmatch(head, body)
        if not found:
            raise ValueError("unrecognized flag rewrite")
        choices = found[3]
        cond = "if" + found[1] + "{" + found[2] + "}"
    yield PUBLISH, "Condition", "Some(c)", cond
    # Parse the remaining arms with the same checks as direct branches.
    arm = r"BranchPredicate::(\w+\{[^{}]+\})(?=\||=>)"
    inner = re.sub(arm, r"MInst::BranchPred{predicate:BranchPredicate::\1,..}", choices)
    for _, sub, pat, rhs in patterns(inner, method):
        yield PUBLISH, sub, pat, rhs


def patterns(body, method):
    while body:
        lhs, arrow, body = body.partition("=>")
        if not arrow:
            raise ValueError(f"expected {method} arm in {lhs[:90]}")
        if body.startswith("{"):
            depth = 0
            for i, c in enumerate(body):
                depth += (c == "{") - (c == "}")
                if depth == 0:
                    break
            if depth:
                raise ValueError(f"incomplete {method} arm")
            rhs, body = body[1:i], body[i+1:].removeprefix(",")
        else:
            hit = re.match(r"(None|Some\(\*?dst\)|Uses::\w+\([^()]*\)),", body)
            if not hit:
                raise ValueError(f"unrecognized {method} result in {body[:90]}")
            rhs, body = hit[1], body[hit.end():]
        if lhs == "MInst::BranchlessFlagPublish{cond,predicate,..}":
            yield from publication_arms(rhs, method)
            continue
        for pat in lhs.split("|"):
            name = re.match(r"MInst::(\w+)", pat)
            if not name or ("=>" in pat):
                raise ValueError(f"expected MInst pattern, found {pat}")
            child = re.findall(r"(?:X86SimdInst|BranchPredicate|PackedLaneCompareRhs)::(\w+)", pat)
            yield name[1], unique(child, method) if child else "", pat, rhs


def source_result(case, method, pat, rhs):
    if method in ("def", "def_mut"):
        if rhs == "None":
            return ()
        if rhs != ("Some(*dst)" if method == "def" else "Some(dst)"):
            raise ValueError(f"unsupported definition access {rhs}")
        if case.name == PUBLISH:
            if pat != "MInst::BranchlessFlagPublish{scratch:dst,..}":
                raise ValueError("unexpected flag destination")
            return case.slot("dst"),
        names = ["dst"]
    elif method == "uses":
        hit = re.fullmatch(r"Uses::(\w+)\(([^()]*)\)", rhs)
        if not hit:
            raise ValueError(f"unknown use list {rhs}")
        names = re.findall(r"\*(\w+)", hit[2])
        if hit[2] != ",".join("*" + k for k in names) or ARITY[len(names)] != hit[1]:
            raise ValueError(f"unknown operand order {rhs}")
    else:
        update = r"if\*(\w+)==old\{\*(\w+)=new;\}"
        pairs = re.findall(update, rhs)
        if re.sub(update, "", rhs) or any(a != b for a, b in pairs):
            raise ValueError(f"unsupported scalar rewrite {rhs}")
        names = [a for a, _ in pairs]
    for field in names:
        if not re.search(rf"[(,{{]{field}[),}}]", pat):
            raise ValueError(f"unbound scalar {field} in {pat}")
    return tuple(case.slot(x) for x in names)


def source(text, cases, method):
    rules = list(patterns(method_source(text, method), method))
    for case in cases:
        arm = unique(((pat, rhs) for name, sub, pat, rhs in rules
                      if name == case.name and (not sub or sub == case.sub)),
                     f"{case.label} in {method}")
        yield source_result(case, method, *arm)


def method_name(text, method):
    receiver = "&mut " if method in ("def_mut", "rewrite_use") else "&"
    return unique((name[3:-1] for name, starts in headers(text).items()
                   if name.startswith("fn native::mir::<impl ") and name.endswith(">::" + method + "(")
                   and text.startswith("_1: " + receiver + "native::mir::MInst", starts[0] + len(name))),
                  "MInst::" + method)


def labels(g, code, prelude, size):
    head, _, branches = code.partition(" -> [")
    match(head, prelude + " switchInt(move $d)")
    hits = re.findall(r"(\d+|otherwise): (bb\d+)", branches)
    if ([k for k, _ in hits] != [str(i) for i in range(size)] + ["otherwise"]
            or g[hits[-1][1]] != "unreachable;"
            or branches != ", ".join(f"{k}: {b}" for k, b in hits) + "];"):
        raise ValueError(f"unsupported discriminants in {code}")
    return [b for _, b in hits[:-1]]


def straight(g, label):
    visited = set()
    parts = []
    while label not in visited:
        visited.add(label)
        code = g[label]
        if edge := re.search(r"goto -> (bb\d+);$", code):
            parts.append(code[:edge.start()])
            label = edge[1]
        else:
            return "".join(parts) + code
    raise ValueError("loop in scalar visitor")


def borrow(code, case, method, alias):
    refs = {}
    declare = r"(_\d+) = &" + ("mut " if method in ("def_mut", "rewrite_use") else "")
    field = re.compile(declare + r"(\([^;]+: native::mir::VReg\)); ")
    while hit := field.match(code):
        addr = hit[2].replace(f"(*{alias})", case.root) if alias else hit[2]
        refs[hit[1]] = unique((i for i, (_, place) in enumerate(case.fields) if place == addr),
                              f"operand of {case.label} at {addr}")
        code = code[hit.end():]
    return code, refs


def destination(code, refs, mutable):
    opt = "Option::<" + ("&mut " if mutable else "") + REG + ">::"
    if code == f"_0 = {opt}None; return;":
        return ()
    read = "no_retag copy $p" if mutable else "copy (*$p)"
    result = match(code, f"$v = {read}; _0 = {opt}Some(move $v); return;")
    return refs[result["p"]],


def operands(g, code, refs):
    values = {}
    while read := re.match(r"(_\d+) = copy \(\*(_\d+)\); ", code):
        values[read[1]] = refs[read[2]]
        code = code[read.end():]
    count = len(values)
    args = ", ".join(f"move $x{i}" for i in range(count))
    call = match(code, f"_0 = Uses::{ARITY[count]}({args})" + CALL)
    match(g[call["next"]], "return;")
    return tuple(values[call[f"x{i}"]] for i in range(count))


def updates(g, code, refs):
    out = []
    while code != "_0 = const (); return;":
        if len(out) >= len(refs):
            raise ValueError(f"unexpected scalar write in {code}")
        guard = match(code, f"$p = &(*$ref); $q = &_2; $flag = <{REG} as PartialEq>::eq(move $p, move $q)" + CALL)
        test = match(g[guard["next"]], BRANCH, flag=guard["flag"])
        code = straight(g, test["no"])
        if straight(g, test["yes"]) != f"(*{guard['ref']}) = copy _3; " + code:
            raise ValueError("rewrite_use does not assign new to the compared field")
        out.append(refs[guard["ref"]])
    return tuple(out)


def publication(g, start, case, method, count):
    """Follow the Option tags and reuse the scalar field and write readers."""
    edit = method == "rewrite_use"
    ref = "&mut " if edit else "&"
    arms = match(g[start], f"$c = {ref}{optional(0, REG)}; $pred = {ref}{optional(1, PREDICATE)}; "
                 "$d = discriminant((*$c)); switchInt(move $d) -> [1: @cond, 0: @other, otherwise: @bad];")
    match(g[arms["bad"]], "unreachable;")
    split = "1: @some, 0: @none" if edit else "0: @none, 1: @some"
    decision = match(g[arms["other"]], "$d = discriminant((*$pred)); switchInt(move $d) -> [" + split +
                     ", otherwise: @bad];", pred=arms["pred"], bad=arms["bad"])
    if case.index is None:
        start = arms["cond"]
        # With a scalar condition, the second optional input is absent.
        if edit:
            g = {**g, arms["other"]: g[decision["none"]]}
        alias, root = arms["c"], case.root
    else:
        code = g[decision["some"]]
        payload_ref = payload("(*" + arms["pred"] + ")", PREDICATE)
        if edit:
            prelude = f"$p = &mut {payload_ref}; $d = discriminant((*$p));"
            alias = match(code.partition(" switchInt")[0], prelude)["p"]
            root = case.root
        else:
            prelude = f"$d = discriminant({payload_ref});"
            alias, root = arms["pred"], optional(1, PREDICATE)
        start = labels(g, code, prelude, count)[case.index]
    code = straight(g, start).replace(f"(*{alias})", root)
    code, refs = borrow(code, case, method, None)
    return updates(g, code, refs) if edit else operands(g, code, refs)


def typed(text, cases, method):
    g = blocks(text, method_name(text, method))
    targets = labels(g, g["bb0"], "$d = discriminant((*_1));", max(c.tag for c in cases) + 1)
    for case in cases:
        start = targets[case.tag]
        alias = None
        if case.sub and method in ("uses", "rewrite_use"):
            if case.name == PUBLISH:
                count = sum(c.tag == case.tag and c.index is not None for c in cases)
                yield publication(g, start, case, method, count)
                continue
            if method == "rewrite_use" and case.name == "BranchPred":
                prelude = f"$tmp = &mut {case.root}; $d = discriminant((*$tmp));"
                alias = match(g[start].partition(" switchInt")[0], prelude)["tmp"]
            else:
                prelude = f"$d = discriminant({case.root});"
            size = sum(c.tag == case.tag for c in cases)
            start = labels(g, g[start], prelude, size)[case.index]
        code, refs = borrow(straight(g, start), case, method, alias)
        if method == "rewrite_use":
            yield updates(g, code, refs)
        elif method == "uses":
            yield operands(g, code, refs)
        else:
            yield destination(code, refs, method == "def_mut")


def option(xs):
    return "some " + str(unique(xs, "destination")) if xs else "none"


def flag_condition(path, mir):
    """The condition check is the first guard on the publication arm.

    Passing it continues to target and predicate validation. It does not
    imply that the rest of the instruction is well formed.
    """
    if mir is None:
        code = clean(path.with_name("mir_verify.rs").read_text())
        first = code.index("MInst::BranchlessFlagPublish", code.index("fnverify_instruction_constraints("))
        guard = re.match(
            r"MInst::BranchlessFlagPublish\{cond,predicate,\.\.\}ifcond\.is_some\(\)(==|!=)predicate\.is_some\(\)"
            r'=>Err\(MirVerifyError::instruction\("OPCODE.FLAG_CONDITION",block,index,'
            r'"flagpublicationrequiresexactlyonecondition",\)\),MInst::BranchlessFlagPublish\{targets,\.\.\}',
            code[first:],
        )
        if guard is None:
            raise ValueError("unexpected flag condition guard")
        return guard[1] == "=="

    g = blocks(mir, "verify_instruction_constraints")
    head, _, table = g["bb0"].partition(" -> [")
    match(head, "$d = discriminant((*_4)); switchInt(move $d)")
    if not re.fullmatch(r"(?:\d+: bb\d+, )+otherwise: bb\d+\];", table):
        raise ValueError("unexpected instruction dispatch in verifier")
    tag = [name for name, _ in enum(path.read_text(), "MInst")].index(PUBLISH)
    label = unique(re.findall(rf"(?:^|, ){tag}: (bb\d+)", table), PUBLISH)
    condition = match(
        g[label],
        "$cond = &(((*_4) as BranchlessFlagPublish).0: std::option::Option<native::mir::VReg>); "
        "$c = &$cond; $pred = &(((*_4) as BranchlessFlagPublish).1: std::option::Option<native::mir::BranchPredicate>); "
        "$p = &$pred; $arg = no_retag copy (*$c); $lhs = Option::<native::mir::VReg>::is_some(copy $arg)" + CALL,
    )
    predicate = match(
        g[condition["next"]],
        "$arg = no_retag copy (*$p); $rhs = Option::<native::mir::BranchPredicate>::is_some(copy $arg)" + CALL,
        p=condition["p"],
    )
    guard = match(
        g[predicate["next"]], "$flag = %op(move $lhs, move $rhs); " + BRANCH,
        lhs=condition["lhs"], rhs=predicate["rhs"],
    )
    error = match(
        g[guard["yes"]],
        '$err = MirVerifyError::instruction::<&str>(const "OPCODE.FLAG_CONDITION", copy _2, copy _3, '
        'const "flag publication requires exactly one condition")' + CALL,
    )
    end = match(g[error["next"]], "_0 = Result::<(), MirVerifyError>::Err(move $err); goto -> @end;", err=error["err"])
    match(g[end["end"]], "return;")
    match(
        g[guard["no"]].partition(";")[0],
        "$targets = &(((*_4) as BranchlessFlagPublish).4: std::boxed::Box<[(i32, native::mir::OpSize)]>)",
    )
    return {"Eq": True, "Ne": False}[guard["op"]]


def emit(path, mir):
    text = path.read_text()
    cases = layout(text)
    if len(cases) != 103:
        raise ValueError("review changed x86 instruction layout")
    visitors = [source(text, cases, key) if mir is None else typed(mir, cases, key) for key in METHODS]
    rows = []
    for case, dst, target, uses, edits in zip(cases, *visitors, strict=True):
        defined = [i for i, (name, _) in enumerate(case.fields) if name == "dst"]
        rows.append(
            f'  ("{case.label}", ⟨{len(case.fields)}, {option(defined)}, {option(dst)}, '
            f'{option(target)}, {list(uses)}, {list(edits)}⟩)'
        )
    op = "==" if flag_condition(path, mir) else "!="
    return """
namespace Optimizer.Projected

def rejectFlagCondition (cond predicate : Bool) : Bool := cond """ + op + """ predicate

theorem flag_condition (cond predicate : Bool) :
    rejectFlagCondition cond predicate = (cond == predicate) := by
  cases cond <;> cases predicate <;> rfl

#print axioms flag_condition

def operands : List (String × Mir.Visitor.Layout) := [
""" + ",\n".join(rows) + """
]

theorem operand_layout : operands.all (fun x => x.2.valid) = true := by decide +kernel

#print axioms operand_layout
end Optimizer.Projected
"""
