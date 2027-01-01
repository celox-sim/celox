"""Translate x86 KnownBits word expressions from Rust and rustc MIR.

Both readers return trees over argument names, field projections and typed
word operations. In particular no truth tables for add, xor or mul are
supplied to the readers. The emitted equations relate the inferred functions
to the ones proved sound by the arbitrary-width arithmetic arguments.
"""

import re
from functools import partial

from arithmetic_rules import LEAN, OPS
from dce_rules import BRANCH, CALL
from typed_rules import blocks, headers, match, unique

PREFIX = "mir_opt::known_bits::"
NAMES = {
    "constant": "constant",
    "truncate": "truncate",
    "join": "join",
    "not": "invert",
    "and": "band",
    "or": "bor",
    "xor": "bxor",
    "add": "add",
    "sub": "sub",
    "mul": "mul",
    "shl": "shl",
    "shr": "shr",
    "refine": "refine",
    "truth": "truth",
    "value": "value",
}
FIELDS = ("zero","one")
BINARY = {"BitAnd": "&", "BitOr":"|", "BitXor":"^", "AddWithOverflow":"+", "SubWithOverflow":"-"}
PRECEDENCE = {"|":1, "^":2, "&":3, "+":4, "-":4}
BASE = {"self":"a","other":"b","mask":"m","shift":"n","value":"x","u64::MAX":"full","0":"0","64":"64"}


def arguments(name):
    if name == "constant":
        return ("value",)
    if name in ("truth", "value", "not"):
        return ("self",)
    if name in ("shl", "shr"):
        return ("self", "shift")
    return ("self", "mask" if name=="truncate" else "other")


def method(text, name):
    return unique((s[3:-1] for s in headers(text) if s.startswith("fn "+PREFIX+"<impl at ")
        and s.endswith(">::"+name+"(")),name)


def source(one, path, name):
    text = one(rf"(?ms)^[ ]{{4}}fn[ ]+{name}\(.*?^[ ]{{4}}\}}",path.read_text())
    text = re.sub(r"//[^\n]*","",text)
    if re.search(r"""['"/]""",text) or text.count("{") != text.count("}"):
        raise ValueError(f"unsupported syntax in {name}")
    return "".join(text.split())


class Parser:
    def __init__(self, code, env):
        self.env = env
        self.tokens = re.findall(r"\w+(?:::\w+)?|[().!&|^+\-]",code)
        if "".join(self.tokens) != code:
            raise ValueError(f"unexpected tokens in {code}")
        self.tokens.reverse()

    def take(self):
        if not self.tokens:
            raise ValueError("incomplete KnownBits expression")
        return self.tokens.pop()

    def have(self, token):
        if self.tokens and self.tokens[-1] == token:
            self.tokens.pop()
            return True
        return False

    def parenthesized(self):
        arg = self.expr()
        if not self.have(")"):
            raise ValueError("unterminated KnownBits expression")
        return arg

    def expr(self, minimum=0):
        if self.have("!"):
            left = ("!",self.expr(5))
        elif self.have("("):
            left = self.parenthesized()
        elif self.have("u32::from"):
            if not self.have("("):
                raise ValueError("expected u8 to u32 conversion")
            left = ("widen",self.parenthesized())
        else:
            left = self.env[self.take()]
        while self.have("."):
            op = self.take()
            if self.have("("):
                args = () if self.have(")") else (self.parenthesized(),)
                left = (op,left,*args)
            elif op in FIELDS:
                left = (op,left)
            else:
                raise ValueError(f"unknown projection {op}")
        while self.tokens and PRECEDENCE.get(self.tokens[-1],-1) >= minimum:
            op = self.take()
            left = (op,left,self.expr(PRECEDENCE[op]+1))
        return left

    def parse(self):
        ast = self.expr()
        if self.tokens:
            raise ValueError(f"unconsumed KnownBits expression {self.tokens}")
        return ast


def source_expr(one,text,name):
    if name=="refine":
        ops=one(r"^fnrefine\(&mutself,computed:Self\)->bool\{letbefore=\*self;"
            r"self\.zero([|&^])=computed.zero;self\.one([|&^])=computed.one;"
            r"debug_assert_eq!\(self\.zero&self\.one,0\);\*self!=before\}$", text)
        return ("bits",*((op,(part,"a"),(part,"b")) for op,part in zip(ops,FIELDS,strict=True)))
    if name=="value":
        op,cmp=one(r"^fnvalue\(self\)->Option<u64>\{\(self\.zero([|&^])self\.one([!=<>]+)u64::MAX\)"
                r"\.then_some\(self\.one\)\}$", text)
        return ("value",op,cmp)
    if name=="truth":
        op,cmp=one(r"^fntruth\(self\)->Option<bool>\{ifself\.one([!=<>]+)0\{Some\(true\)\}"
                r"else\{\(self\.zero([!=<>]+)u64::MAX\)\.then_some\(false\)\}\}$",text)
        return ("truth",op,cmp)
    types = {"self":"self","value":"value:u64","mask":"mask:u64","other":"other:Self","shift":"shift:u8"}
    signature="fn"+name+"("+",".join(types[x] for x in arguments(name))+")->Self"
    body=one("^"+re.escape(signature)+r"\{(.*)\}$",text)
    env=BASE.copy()

    def parse(code):
        return Parser(code,env).parse()

    while body.startswith("let"):
        ident,expression,body=one(r"^let(?:mut)?(\w+)=([^;]+);(.+)$",body)
        if ident in env:
            raise ValueError(f"shadowed local {ident}")
        env[ident]=parse(expression)
    if body.startswith("iflet"):
        check,op,high,body=one(r"^ifletSome\(max\)=([^{}]+)\{zero([|^&])=([^;]+);\}(.*)$",body)
        tested=parse(check)
        env["max"]=("some",tested)
        env["zero"]=("if",tested,(op,env["zero"],parse(high)),env["zero"])
    if not body.startswith("Self{"):
        return parse(body)
    first,last=one(r"^Self\{zero(?::([^,]*))?,one:([^,]+),?\}$",body)
    return ("bits",parse(first or "zero"),parse(last))


def from_source(function,one,path):
    one(r"structKnownBits\{zero:u64,one:u64,\}","".join(path.read_text().split()))
    return {name:source_expr(one,source(one,path,name),name) for name in NAMES}


def special(g,name):
    if name=="value":
        result=match(g["bb0"],"$a = copy (_1.0: u64); $b = copy (_1.1: u64); "
            "$word = %op(move $a, move $b); $test = %cmp(move $word, const core::num::<impl u64>::MAX); "
            "$v = copy (_1.1: u64); _0 = core::bool::<impl bool>::then_some::<u64>(move $test, move $v)"+CALL)
        match(g[result["next"]],"return;")
        return ("value",BINARY[result["op"]],OPS[result["cmp"]])
    if name=="truth":
        test=match(g["bb0"],"$x = copy (_1.1: u64); $flag = %op(move $x, const 0_u64); "+BRANCH)
        yes=match(g[test["yes"]],"_0 = Option::<bool>::Some(const true); goto -> @end;")
        no=match(g[test["no"]],"$v = copy (_1.0: u64); $test = %cmp(move $v, const core::num::<impl u64>::MAX); "
             "_0 = core::bool::<impl bool>::then_some::<bool>(move $test, const false)"+CALL,next=yes["end"])
        match(g[yes["end"]],"return;")
        return ("truth",OPS[test["op"]],OPS[no["cmp"]])
    test=match(g["bb0"],"$old = copy (*_1); $z = copy (_2.0: u64); "
        "((*_1).0: u64) = %left(copy ((*_1).0: u64), move $z); $o = copy (_2.1: u64); "
        "((*_1).1: u64) = %right(copy ((*_1).1: u64), move $o); "
        "$x = copy ((*_1).0: u64); $y = copy ((*_1).1: u64); $m = BitAnd(move $x, move $y); "
        "$v = &$m; $r = const native::mir_opt::known_bits::KnownBits::refine::promoted[0]; "
        "$pair = (move $v, move $r); $l = copy ($pair.0: &u64); $h = copy ($pair.1: &u64); "
        "$a = copy (*$l); $b = copy (*$h); $flag = Eq(move $a, move $b); "+BRANCH)
    changed=match(g[test["yes"]],"$a = &(*_1); $b = &$old; "
        "_0 = <KnownBits as PartialEq>::ne(move $a, move $b)"+CALL, old=test["old"])
    match(g[changed["next"]],"return;")
    return ("bits",(BINARY[test["left"]],("zero","a"),("zero","b")),
        (BINARY[test["right"]],("one","a"),("one","b")))



LITERALS = {"const core::num::<impl u64>::MAX":"full","const 64_u32":"64","const 0_u64":"0"}
CALLS = {"<u32 as From<u8>>::from":"widen","<u32 as Ord>::min":"min",
    "Option::<u64>::unwrap_or":"unwrap_or","KnownBits::add":"add","KnownBits::not":"not",
    **{"core::num::<impl u64>::"+n:n for n in ("wrapping_mul","wrapping_add","checked_mul",
        "leading_zeros","trailing_zeros","checked_shl","checked_shr")}}


def operand(s, env):
    if s in LITERALS:
        return LITERALS[s]
    if m:=re.fullmatch(r"(?:copy|move) (_\d+)",s):
        return env[m[1]]
    if m:=re.fullmatch(r"copy \((_\d+)\.([01]): u64\)",s):
        return (FIELDS[int(m[2])],env[m[1]])
    if m:=re.fullmatch(r"move \((_\d+)\.0: u32\)",s):
        node=env[m[1]]
        if node[0] in ("+","-"):
            return node
    if m:=re.fullmatch(r"copy \(\((_\d+) as Some\)\.0: u64\)",s):
        return ("some",env[m[1]])
    raise ValueError(f"unsupported operand {s}")


def assignment(s,env,call):
    if m:=re.fullmatch(r"KnownBits \{ zero: (.*), one: (.*) \}",s):
        return ("bits",operand(m[1],env),operand(m[2],env))
    if m:=re.fullmatch(r"([^ (][^(]*[^ (])\((.+)\)",s):
        if call:
            op=CALLS[m[1]]
        else:
            op={**BINARY,"Not":"!"}[m[1]]
        return (op,*(operand(x,env) for x in m[2].split(", ")))
    if call:
        raise ValueError(f"invalid call {s}")
    return operand(s,env)


def linear(g,name):
    """Follow the word computations and join the checked product at its successor."""
    seen=set()

    def walk(bb,env,stop=None):
        while bb != stop:
            if bb in seen:
                raise ValueError(f"unexpected cycle in {name}")
            seen.add(bb)
            code=g[bb]
            if "switchInt" in code:
                test=match(code,"$v = discriminant($opt); switchInt(move $v) -> [1: @yes, 0: @join, otherwise: @bad];")
                match(g[test["bad"]],"unreachable;")
                seen.add(test["bad"])
                cond=env[test["opt"]]
                if cond[0]!="checked_mul":
                    raise ValueError("expected the checked product")
                updated=env.copy()
                walk(test["yes"],updated,test["join"])
                for k,v in env.items():
                    if updated[k] != v:
                        env[k]=("if",cond,updated[k],v)
                bb=test["join"]
                continue
            steps=code.removesuffix(";").split("; ")
            term=steps.pop()
            if term=="return" or term.startswith("goto -> "):
                bb=term.removeprefix("goto -> ") if term!="return" else None
                call=False
            elif assertion:=re.fullmatch(
                    r'assert\(!move \((_\d+)\.1: bool\), "attempt to compute `\{\} ([+-]) \{\}`, which would overflow", (.+), (.+)\)'
                    r" -> \[success: (bb\d+), unwind continue\]",term):
                expected=(assertion[2],operand(assertion[3],env),operand(assertion[4],env))
                bb=assertion[5]
                call=False
            else:
                edge=re.fullmatch(r"(.+) -> \[return: (bb\d+), unwind continue\]",term)
                if not edge:
                    raise ValueError(f"unexpected terminator {term}")
                steps.append(edge[1])
                bb=edge[2]
                call=True
            for i,s in enumerate(steps):
                dest,rhs=s.split(" = ")
                env[dest]=assignment(rhs,env,call and i==len(steps)-1)
            if term.startswith("assert") and env[assertion[1]] != expected:
                raise ValueError("arithmetic assertion changed")

    data={f"_{i}":BASE[x] for i,x in enumerate(arguments(name),1)}
    walk("bb0",data)
    if seen!=set(g):
        raise ValueError(f"unread blocks in {name}")
    return data["_0"]


def from_mir(text):
    result={}
    for name in NAMES:
        g=blocks(text,method(text,name))
        result[name]=special(g,name) if name in ("refine","value","truth") else linear(g,name)
    return result


SYMBOLS = {"&":"&&&","^":"^^^","|":"|||","+":"+","-":"-","wrapping_add":"+","wrapping_mul":"*"}
TYPES={"a":"KnownBits","b":"KnownBits","n":"Nat","m":"Word","x":"Word"}


def lean(node):
    if isinstance(node,str):
        return "(BitVec.allOnes 64)" if node=="full" else node
    match node:
        case ("bits",z,o):
            return f"⟨{lean(z)}, {lean(o)}⟩"
        case ("truth",ne,eq):
            return f"if a.one {LEAN[ne]} 0 then some true else if a.zero {LEAN[eq]} BitVec.allOnes 64 then some false else none"
        case ("value",op,eq):
            return f"if a.zero {SYMBOLS[op]} a.one {LEAN[eq]} BitVec.allOnes 64 then some a.one else none"
        case ("!",x):
            return f"(~~~{lean(x)})"
        case ("not",x):
            return f"(KnownBits.invert {lean(x)})"
        case ("add",x,y):
            return f"(KnownBits.add {lean(x)} {lean(y)})"
        case ("min",x,y):
            return f"(min {lean(x)} {lean(y)})"
        case ("widen","n"):
            return "n"
        case ("zero"|"one" as field,x):
            return f"{lean(x)}.{field}"
        case ("trailing_zeros"|"leading_zeros" as op,x):
            count="ctz" if op=="trailing_zeros" else "clz"
            return f"{lean(x)}.{count}.toNat"
        case ("unwrap_or",("checked_shl"|"checked_shr" as op,x,y),"0"):
            shift="<<<" if op=="checked_shl" else ">>>"
            return f"({lean(x)} {shift} {lean(y)})"
        case ("some",("checked_mul",x,y)):
            return f"({lean(x)} * {lean(y)})"
        case ("if",("checked_mul",x,y),yes,no):
            return f"(if {lean(x)}.toNat * {lean(y)}.toNat < 2^64 then {lean(yes)} else {lean(no)})"
        case (op,x,y) if op in SYMBOLS:
            return f"({lean(x)} {SYMBOLS[op]} {lean(y)})"
    raise ValueError(f"no translation for {node}")


def emit(data):
    parts=["\nnamespace Optimizer.Projected\nopen MirDce Mir.Arithmetic\n"]
    for name,model in NAMES.items():
        vs=[BASE[v] for v in arguments(name)]
        args=" ".join(f"({v} : {TYPES[v]})" for v in vs)
        result={"truth":"Option Bool","value":"Option Word"}.get(name,"KnownBits")
        function="kb"+name.title()
        params=" ".join(vs)
        proof="by rfl"
        if name=="mul":
            proof="""by
  unfold kbMul KnownBits.mul KnownBits.high
  split
  · rfl
  · dsimp only
    have z (w : Word) : w ||| 0 = w := BitVec.or_zero
    rw [z]; rfl"""
        parts.append(f"""
def {function} {args} : {result} :=
  {lean(data[name])}

theorem kb_{name} {args} :
    {function} {params} = KnownBits.{model} {params} := {proof}

#print axioms kb_{name}
""")
    return "".join(parts)+"end Optimizer.Projected\n"


def selector(name):
    return partial(method,name=name)
