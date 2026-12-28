"""Lower a private snapshot of Celox transition SIR to standalone C23."""

import json
import re
import sys

from clock import clock_trace
from packing import pack
from sir import block_order, instructions, require, unpack
from sir import width as reg_width


def runtime(v, sites):
    s = sites[v["site_id"]]
    kind = s["kind"]
    args = v["args"]
    if kind == "Finish":
        return "return 0;"
    fatal = kind == {"Report": "Fatal"}
    require(
        fatal or kind in ("Display", "Write"),
        "only display, write, fatal and finish are supported",
    )
    fmt = s["template"] or ""
    require(
        not s["time_format_arg"]
        and not any(s["arg_is_string"])
        and not any(s["arg_is_handle"])
        and not any(s["arg_float_precision"])
        and not s["deferred"],
        "time, strings, handles, floats or deferred output",
    )
    require(
        fmt.isascii() and not any(ord(c) < 32 and c not in "\n\r\t" for c in fmt),
        "non-ASCII or control bytes in display format",
    )
    it = iter(zip(args, s["arg_widths"], s["arg_signed"]))
    values = []

    def conv(m):
        if m[0] == "%%":
            return "%%"
        item = next(it, None)
        require(item is not None, "missing display argument")
        x, w, sg = item
        require(w <= 64, "display operand wider than 64 bits")
        spec, op = m.groups()
        # Match FieldSpec's width cap and SV padding rules. printf pads
        # hex fields with spaces by default and has no zero flag for %c.
        field = min(int(spec or "0"), 1 << 16)
        digits = str(field) if field else ""
        if op == "c":
            values.append(f"(int)(unsigned char)r{x}")
            return "%" + digits + "c"
        if op == "h":
            spec = "0" + (digits if spec else str((w + 3) // 4))
            c = "x"
        else:
            c = "d" if sg else "u"
            if spec:
                spec = ("0" if spec.startswith("0") else "") + digits
            else:
                spec = str(len(str(2 ** (w - int(sg)) - 1)) + int(sg))
        expr = sign(r(x), w) if sg and op == "d" else r(x)
        values.append(("(long long)" if c == "d" else "(unsigned long long)") + expr)
        return "%" + spec + "ll" + c

    require(
        not re.search(r"%(?![0-9]*[hdc])", fmt.replace("%%", "")),
        "display format (expected %d, %h, %c or %%)",
    )
    out = re.sub(r"%%|%([0-9]*)([hdc])", conv, fmt)
    require(
        len(values) == len(args) - int(s["timestamp_arg"]),
        "format and argument count disagree",
    )
    if kind != "Write":
        out += "\n"
    return (
        "printf("
        + ",".join([json.dumps(out), *values])
        + ");"
        + ("return 3;" if fatal else "")
    )


def r(v):
    return "r" + str(v)


def cast(x, w):
    return f"((U{w})({x}))"


def lit(x, w):
    if x < 2**64:
        return hex(x) + "ull"
    return f"(({cast(lit(x >> 64, w), w)}<<64)|{hex(x & ((1 << 64) - 1))}ull)"


def sign(x, w):
    # C23 does not have a signed _BitInt(1).
    return f"((_BitInt(2))(-(_BitInt(2)){x}))" if w == 1 else f"((_BitInt({w})){x})"


def binop(a, b, op, w, A, B):
    simple = {
        "Add": "+",
        "Sub": "-",
        "Mul": "*",
        "And": "&",
        "Or": "|",
        "Xor": "^",
        "Eq": "==",
        "Ne": "!=",
        "EqCase": "==",
        "NeCase": "!=",
        "LogicAnd": "&&",
        "LogicOr": "||",
        "EqWildcard": "==",
    }
    if op in simple:
        if op in ["Add", "Sub", "Mul"] and w > max(A, B):
            a = cast(a, w)
        return f"({a}{simple[op]}{b})"
    if op == "DivU":
        return f"({b}?{a}/{b}:0)"
    if op in ["Shl", "Shr", "Sar"]:
        require(A == w, "mixed-width shift")
        if op == "Sar" and B < A.bit_length():
            return f"({sign(a, A)} >> {b})"
        if op == "Sar":
            return f"({sign(a, A)} >> ({b}>={A}?{A - 1}:{b}))"
        core = f"({a} {'<<' if op == 'Shl' else '>>'} {b})"
        return core if B < A.bit_length() else f"({b}>={A}?0:{core})"
    if op in ("LtS", "LeS", "GtS", "GeS", "LtU", "LeU", "GtU", "GeU"):
        m = {"Lt": "<", "Le": "<=", "Gt": ">", "Ge": ">="}[op[:2]]
        if op[-1] == "S":
            a, b = sign(a, A), sign(b, B)
        return f"({a}{m}{b})"
    raise ValueError(f"binary operator {op}")


def unop(x, op, A):
    if op in ["ToTwoState", "Ident", "Plus"]:
        return x
    if op == "And":
        return f"({x}==~(U{A})0)"
    if op == "Or":
        return f"({x}!=0)"
    if op == "Xor":
        require(A <= 64, "parity wider than 64 bits")
        return "__builtin_parityll(" + x + ")"
    return {"Minus": "-", "BitNot": "~", "LogicNot": "!"}[op] + x


def generate(snapshot, scalar):
    meta, events, obs, slot, init, sites, time_slots, process, delay_codes = snapshot

    def key(k):
        return (k["instance_id"], k["var_id"])

    index = {key(k): i for i, (k, *_) in enumerate(meta)}

    def home(k):
        return meta[index[key(k)]][1]

    def prop(k):
        return meta[index[key(k)]][-1]

    def writes(units):
        return {
            home(i["Store"][0]) for t in units for i in instructions(t) if "Store" in i
        }

    def reads(units):
        return {
            home(i["Load"][1]) for t in units for i in instructions(t) if "Load" in i
        }

    require(len({home(k) for k, u in events}) == 1, "expected one clock domain")
    clock = home(events[0][0])
    phases = {prop(k)["kind"]: u for k, u in events}
    require(
        len(phases) == len(events) and set(phases) <= {"ClockPosedge", "ClockNegedge"},
        "expected at most one transition per clock edge",
    )
    rise = phases.get("ClockPosedge", [])
    fall = phases.get("ClockNegedge", [])
    units = obs + rise + fall
    require(clock not in reads(units) | writes(units), "clock used as data")
    require(
        all("RuntimeEvent" not in i for t in obs for i in instructions(t)),
        "combinational runtime events",
    )
    # Omit the second settle only if the falling edge cannot see comb outputs.
    require(
        not reads(fall) & writes(obs),
        "falling edge requires another combinational evaluation",
    )
    require(
        any(
            "RuntimeEvent" in i
            and sites[i["RuntimeEvent"]["site_id"]]["kind"] == "Finish"
            for t in rise + fall
            for i in instructions(t)
        ),
        "expected a self-terminating benchmark with $finish",
    )
    # The scheduler normally supplies the time. Allow only the implicit
    # timestamp on a terminal $fatal report, which the model does not print.
    times = {home(k) for k in time_slots}

    def check_time_load(block, pos, load):
        tail = block["instructions"][pos + 1 :]
        event = tail[0].get("RuntimeEvent") if len(tail) == 1 else None
        require(
            event
            and "Error" in block["terminator"]
            and sites[event["site_id"]]["kind"] == {"Report": "Fatal"}
            and sites[event["site_id"]]["timestamp_arg"]
            and event["args"][-1] == load[0]
            and load[0] not in event["args"][:-1],
            "simulation time cannot be observed",
        )

    used = {}

    def record(address):
        _, base, bits, array, info = meta[index[key(address)]]
        if not array and info["array_dims"] == [1]:
            array = {"element_width": bits, "element_count": 1}
        if base in used:
            require(
                used[base][:2] == (bits, array),
                "aliased objects have different storage shapes",
            )
        used[base] = (bits, array, info)

    for unit in units:
        for block in unit["blocks"].values():
            for pos, inst in enumerate(block["instructions"]):
                if "Load" in inst:
                    load = inst["Load"]
                    if home(load[1]) in times:
                        check_time_load(block, pos, load)
                    record(load[1])
                elif "Store" in inst:
                    record(inst["Store"][0])
                elif "Commit" in inst:
                    record(inst["Commit"][0])
                    record(inst["Commit"][1])

    def loc(k):
        n = meta[index[key(k)]][1]
        return n, used[n]

    def sym(k):
        n, _ = loc(k)
        return ("w" if k.get("region", 0) == 1 else "s") + str(n)

    def access(k, o, w):
        _n, (sz, v, _p) = loc(k)
        z = sym(k)
        if "Static" in o:
            off = o["Static"]
            if v:
                require(k["region"] != 1, "working array")
                i, off = divmod(off, v["element_width"])
                require(
                    0 <= i < v["element_count"], "constant array index out of range"
                )
                z += f"[{i}]"
                sz = v["element_width"]
        else:
            require(k["region"] != 1, "working array")
            a = o["Element"]
            require(
                v
                and a["dynamic_bit_offset"] is None
                and a["element_width"] == v["element_width"],
                "expected a single array element with a constant bit offset",
            )
            off = a["bit_offset"]
            sz = v["element_width"]
            idx = r(a["index"])
            z += f"[{idx}]"
        require(0 <= off and off + w <= sz, "access crosses a storage element")
        return z, off, sz

    def store(z, off, sz, w, x):
        if w == sz:
            return z + "=" + x + ";"
        return f"{z}=({z}&~((U{sz})(~(U{w})0)<<{off}))|((U{sz})((U{w})({x}))<<{off});"

    def emit(unit, number):
        """Registers and exit labels are local to one scheduled SIR unit."""

        def width(reg):
            return reg_width(unit, reg)

        def edge(pair):
            # Materialize all arguments before updating any block parameter.
            dest, args = pair
            params = unit["blocks"][str(dest)]["params"]
            require(len(args) == len(params), "block argument count")
            temps = "".join(
                f"U{width(p)} tmp{p}=r{arg};" for p, arg in zip(params, args)
            )
            copies = "".join(f"r{p}=tmp{p};" for p in params)
            return "{" + temps + copies + f"goto L{number}_{dest};" + "}"

        lines = []
        declarations = []
        pending = {}
        put = lines.append

        def checked_access(address, offset, bits):
            place = access(address, offset, bits)
            if "Element" in offset:
                index = offset["Element"]["index"]
                count = loc(address)[1][1]["element_count"]
                if width(index) >= count.bit_length():
                    put(f"if (r{index}>={count}) return 7;")
            return place

        def write_store(inst, fields):
            address, offset, bits, value, *effects = fields
            require(
                not any(effects) and address["region"] in (0, 1, 2),
                "unsupported store effects or region",
            )
            target, shift, size = checked_access(address, offset, bits)
            if id(inst) in replace:
                put(replace[id(inst)])
                return
            if id(inst) in after:
                put(after[id(inst)])
            if address["region"] != 2:
                put(store(target, shift, size, bits, r(value)))
                return

            # Sparse nonblocking stores must capture both index and value
            # now. A store skipped by a branch has no entry at publication.
            base, (_, array, _) = loc(address)
            require(array and array["element_count"] < 2**32, "sparse store shape")
            writes = pending.setdefault(base, [])
            tag = f"p{base}_{len(writes)}"
            index = (
                r(offset["Element"]["index"])
                if "Element" in offset
                else str(offset["Static"] // size)
            )
            declarations.append(f"uint32_t {tag}=UINT32_MAX; U{bits} {tag}v=0;")
            put(f"{tag}={index}; {tag}v=r{value};")
            writes.append(
                f"if ({tag}!=UINT32_MAX) "
                + store(f"s{base}[{tag}]", shift, size, bits, tag + "v")
            )

        def commit(fields):
            source, dest, offset, bits, effects = fields
            regions = (source["region"], dest["region"])
            require(
                not effects and regions in [(2, 0), (1, 0), (0, 1)],
                "unsupported commit",
            )
            require(
                home(source) == home(dest), "commit between different storage objects"
            )
            if source["region"] == 2:
                base, (_, array, _) = loc(source)
                require(
                    offset == {"Static": 0}
                    and array
                    and bits == array["element_width"] * array["element_count"],
                    "partial sparse commit",
                )
                require(base in pending, "sparse commit without stores")
                lines.extend(pending.pop(base))
            else:
                require(not loc(dest)[1][1], "array commit")
                target, shift, size = access(dest, offset, bits)
                put(store(target, shift, size, bits, f"({sym(source)}>>{shift})"))

        def expression(op, fields):
            require(
                op in {"Imm", "Binary", "Unary", "Load", "Concat", "Slice", "Mux"},
                f"instruction {op}",
            )
            dest, *args = fields
            bits = width(dest)
            if op == "Imm":
                (literal,) = args
                require(not unpack(literal["mask"]), "unknown immediate bits")
                return lit(unpack(literal["payload"]), bits)
            if op == "Binary":
                left, kind, right = args
                return binop(r(left), r(right), kind, bits, width(left), width(right))
            if op == "Unary":
                kind, value = args
                return unop(r(value), kind, width(value))
            if op == "Load":
                address, offset, length = args
                require(
                    address["region"] in (0, 1) and bits == length, "unsupported load"
                )
                target, shift, _ = checked_access(address, offset, length)
                return f"({target}>>{shift})"
            if op == "Concat":
                (parts,) = args
                pieces = []
                shift = 0
                for reg in reversed(parts):
                    pieces.append(f"((U{bits})r{reg}<<{shift})")
                    shift += width(reg)
                require(shift == bits, "concat width")
                return "|".join(pieces)
            if op == "Slice":
                reg, shift, length = args
                require(
                    length == bits and shift + length <= width(reg),
                    "out of range slice",
                )
                return f"(r{reg}>>{shift})"
            condition, yes, no = args
            return f"(r{condition}?r{yes}:r{no})"

        for block in block_order(unit):
            put(f"L{number}_{block['id']}:;")
            for inst in block["instructions"]:
                op, fields = next(iter(inst.items()))
                if op == "RuntimeEvent":
                    put(runtime(fields, sites))
                elif op == "Store":
                    write_store(inst, fields)
                elif op == "Commit":
                    commit(fields)
                else:
                    value = expression(op, fields)
                    dest = fields[0]
                    put(f"r{dest}=(U{width(dest)})({value});")
            term = block["terminator"]
            if term == "Return":
                put(f"goto done{number};")
            elif "Jump" in term:
                put(edge(term["Jump"]))
            elif "Error" in term:
                put("return 2;")
            else:
                branch = term["Branch"]
                put(
                    f"if(r{branch['cond']}){edge(branch['true_block'])}else{edge(branch['false_block'])}"
                )
        require(not pending, "missing sparse commit")
        print("{")
        for reg in unit["register_map"]:
            print(f"U{width(reg)} r{reg};")
        print(*declarations, *lines, sep="\n")
        print(f"done{number}:;", "}")

    widths = {reg_width(t, k) for t in units for k in t["register_map"]}
    widths.update(v["element_width"] if v else w for w, v, _ in used.values())
    widths.update(i["Store"][2] for t in units for i in instructions(t) if "Store" in i)
    widths.update(
        item["bit_width"] for entry in init for item in entry["data"].get("Writes", [])
    )
    widths.update(range(1, 65))
    require(all(0 < w <= 8388608 for w in widths), "invalid _BitInt width")

    replace, after, extras = {}, {}, []
    if not scalar:
        explicit_init = {home(i["address"]) for i in init if "Packed" not in i["data"]}
        replace, after, extras = pack(units, obs, home, used, explicit_init)
    print("#include <stdio.h>\n#include <stdint.h>\n#include <ctype.h>")
    for i in sorted(widths):
        print(f"typedef unsigned _BitInt({i}) U{i};")
    print("int main(void){")
    for n, (w, v, p) in sorted(used.items()):
        if v:
            print(f"static U{v['element_width']} s{n}[{v['element_count']}];")
        else:
            print(f"U{w} s{n}=0,w{n}=0;")
    for entry in init:
        k = entry["address"]
        a = home(k)
        data = entry["data"]
        if a not in used and a != clock:
            continue
        if "Packed" in data:
            d = data["Packed"]
            require(
                not any(x & ~y for x, y in zip(d["value"], d["mask"])),
                "nonzero packed initialization",
            )
            continue
        if a == clock:
            require(
                "Writes" in data
                and all(
                    not unpack(item["value_bytes"]) and not unpack(item["mask_bytes"])
                    for item in data["Writes"]
                ),
                "clock must start low",
            )
            continue
        sz, v, _ = used[a]
        if "Writes" in data:
            require(not v, "partial array initialization")
            for item in data["Writes"]:
                value = unpack(item["value_bytes"]) & ~unpack(item["mask_bytes"])
                require(
                    item["bit_offset"] + item["bit_width"] <= sz, "initializer range"
                )
                print(
                    store(
                        sym(k),
                        item["bit_offset"],
                        sz,
                        item["bit_width"],
                        lit(value, sz),
                    )
                )
        else:
            d = data["MemoryFile"]
            limits = d["addressing"]["Range"]
            require(
                not d.get("base_key")
                and not d.get("index_members")
                and not d.get("word_members")
                and d["file"].isascii(),
                "unsupported memory initialization",
            )
            require(
                d["radix"] == 16 and d["element_width"] <= 64 and not d["base"] and v,
                "expected a hex memory file with words up to 64 bits",
            )
            require(
                limits["left"] == limits["start"] == 0
                and limits["right"] == limits["finish"] == v["element_count"] - 1,
                "expected a zero-based ascending memory range",
            )
            require(
                d["element_width"] == v["element_width"]
                and all(32 <= ord(c) < 127 for c in d["file"]),
                "unsupported memory filename or word size",
            )
            print("{")
            print(f'FILE *fp=fopen({json.dumps(d["file"])},"r"); if(!fp) return 5;')
            print("unsigned index=0; int ch; uint64_t word;")
            print("while ((ch=fgetc(fp))!=EOF) {")
            print("if (isspace(ch)) continue; word=0;")
            print("do { if (!isxdigit(ch)) return 5;")
            print("word=(word<<4) | (isdigit(ch) ? ch-'0' : tolower(ch)-'a'+10);")
            print("ch=fgetc(fp); } while(ch!=EOF && !isspace(ch));")
            print(f"if (index>={v['element_count']}) return 5; s{a}[index++]=word;")
            print("} if (ferror(fp)) return 5; fclose(fp); }")

    for a, x in clock_trace(
        process, slot, clock, home, prop, units, delay_codes
    ).items():
        if a in used:
            print(f"s{a}={x};")
    for decl in extras:
        print(decl)
    print("for(;;){")
    for j, t in enumerate(units):
        if j == len(obs):
            print("/* rising edge */")
        emit(t, j)
    print("}}")


if __name__ == "__main__":
    try:
        generate(json.load(sys.stdin), "--scalar" in sys.argv)
    except (
        ValueError,
        TypeError,
        KeyError,
        IndexError,
        StopIteration,
        RecursionError,
        OverflowError,
    ) as error:
        sys.exit(f"unsupported benchmark SIR: {error}")
