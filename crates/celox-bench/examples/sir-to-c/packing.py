"""Zip full runs of one-bit working stores into unsigned words.

Only rewrite a straight-line run covering every lane in order. The original
scalar definitions stay in the C output for other uses. Clang drops dead
ones. A mismatch anywhere leaves the entire group unchanged.
"""

import itertools
import sys
from collections import Counter, defaultdict

from sir import successors, unpack, width


def pack(units, obs, home, used, explicit_init):
    replace = {}
    after = {}
    extras = []

    predecessors = {}
    defs = {}
    writers = defaultdict(list)
    groups = defaultdict(list)
    loads = Counter()
    for j, t in enumerate(units):
        pred = Counter()
        for bid, b in t["blocks"].items():
            term = b["terminator"]
            if "Jump" in term:
                pred[term["Jump"][0]] += 1
            if "Branch" in term:
                for k in ["true_block", "false_block"]:
                    pred[term["Branch"][k][0]] += 1
            for pos, i in enumerate(b["instructions"]):
                op, v = next(iter(i.items()))
                if op == "Commit" and v[1]["region"] == 0:
                    writers[home(v[1])].append(
                        (j, b["id"], pos, {"Store": [v[1]], "is_commit": True})
                    )
                if op == "Store":
                    a = home(v[0])
                    writers[a].append((j, b["id"], pos, i))
                    if v[0]["region"] == 1 and v[2] == 1 and "Static" in v[1]:
                        groups[j, a].append((v[1]["Static"], b["id"], pos, i))
                elif op != "Commit" and op != "RuntimeEvent":
                    defs[j, v[0]] = op, v
                    if op == "Load":
                        loads[home(v[1]), v[1]["region"]] += 1
        predecessors[j] = pred

    class Skip(Exception):
        pass

    def check(b):
        if not b:
            raise Skip

    def uniform(items):
        check(all(v == items[0] for v in items))
        return items[0]

    def merge(j, xs, src=False):
        check(all(width(units[j], x) == 1 for x in xs))
        if all(x == xs[0] for x in xs):
            check(width(units[j], xs[0]) == 1)
            return f"(-((uint64_t)r{xs[0]}))"
        ops, vs = zip(*(defs[j, x] for x in xs))
        op = uniform(ops)

        def child(n):
            return merge(j, [v[n] for v in vs], src)

        if op == "Binary":
            k = uniform([v[2] for v in vs])
            if k in ("Eq", "EqCase"):
                for side in (1, 3):
                    if not all(v[side] == vs[0][side] for v in vs):
                        continue
                    idx = vs[0][side]
                    bits = width(units[j], idx)
                    operand = idx
                    # Strip a zero extension of the index for the shift bound.
                    if bits > 6:
                        kind, val = defs[j, idx]
                        check(kind == "Concat" and len(val[1]) == 2)
                        kind, zero = defs[j, val[1][0]]
                        check(
                            kind == "Imm"
                            and not unpack(zero[1]["payload"])
                            and not unpack(zero[1]["mask"])
                        )
                        operand = val[1][1]
                    bound = width(units[j], operand)
                    check(bound <= 6)
                    constants = []
                    for v in vs:
                        code, val = defs[j, v[4 - side]]
                        check(
                            code == "Imm"
                            and not unpack(val[1]["mask"])
                            and width(units[j], val[0]) == bits
                        )
                        constants.append(unpack(val[1]["payload"]))
                    start = constants[0]
                    check(
                        constants == list(range(start, start + len(xs)))
                        and start + len(xs) <= 1 << bound
                    )
                    return f"((1ull<<r{operand})>>{start})"
                raise Skip
            symbol = {
                "LogicAnd": "&",
                "LogicOr": "|",
                "And": "&",
                "Or": "|",
                "Xor": "^",
            }[k]
            return "(" + child(1) + symbol + child(3) + ")"
        if op == "Unary":
            mode = uniform([v[1] for v in vs])
            if mode in ("Ident", "ToTwoState"):
                return child(2)
            check(mode in ("LogicNot", "BitNot"))
            return "(~" + child(2) + ")"
        if op == "Slice":
            reg = uniform([v[1] for v in vs])
            off = vs[0][2]
            check(all(v[3] == 1 and v[2] == off + k for k, v in enumerate(vs)))
            return f"((uint64_t)(r{reg}>>{off}))"
        if op == "Load" and not src:
            base = vs[0][2].get("Static")
            h = home(vs[0][1])
            if (
                base is not None
                and not used[h][1]
                and all(
                    home(v[1]) == h
                    and v[1]["region"] == 0
                    and v[2] == {"Static": base + k}
                    and v[3] == 1
                    for k, v in enumerate(vs)
                )
            ):
                check(
                    not any(
                        unit == j
                        and instruction["Store"][0]["region"] == 0
                        and not instruction.get("is_commit")
                        for unit, _, _, instruction in writers[h]
                    )
                )
                # Reject when a commit to the loaded word precedes the last read.
                check(h not in commits_before)
                return f"((uint64_t)(s{h}>>{base}))"
            entries = []
            for v in vs:
                a = home(v[1])
                check(
                    v[1]["region"] == 0
                    and v[2] == {"Static": 0}
                    and v[3] == 1
                    and used[a][0] == 1
                )
                check(len(writers[a]) == 1 and a not in explicit_init)
                entries.append(writers[a][0])
            owner, block = uniform([(j, b) for j, b, p, i in entries])
            check(
                owner < len(obs)
                and j >= len(obs)
                and len({home(v[1]) for v in vs}) == len(vs)
            )
            check(all(i["Store"][0]["region"] == 0 for _, _, _, i in entries))
            # Every exit from the producer unit must pass through the store
            # block. Otherwise a packed temporary could retain an old value.
            todo = [units[owner]["entry_block_id"]]
            seen = set()
            while todo:
                node = todo.pop()
                if node in seen or node == block:
                    continue
                seen.add(node)
                term = units[owner]["blocks"][str(node)]["terminator"]
                check(term != "Return")
                todo.extend(successors(term))
            expr = merge(owner, [i["Store"][3] for _, _, _, i in entries], True)
            last = max(entries, key=lambda entry: entry[2])[-1]
            tmp = "packed" + str(len(extras) + len(staged))
            staged.append((last, tmp, expr))
            return tmp
        raise Skip

    for (j, a), items in groups.items():
        size = used[a][0]
        if used[a][1] or not 4 <= size <= 64 or len(items) != size or loads[a, 1]:
            continue
        t = units[j]
        staged = []
        try:
            items.sort(key=lambda item: item[0])
            check([x[0] for x in items] == list(range(size)))
            # No branches into the middle, no other stores or commits in between.
            for (_, bid, p, i), (_, nb, q, _) in itertools.pairwise(items):
                b = t["blocks"][str(bid)]
                if nb == bid:
                    check(q > p)
                    inter = b["instructions"][p + 1 : q]
                else:
                    check(
                        b["terminator"] == {"Jump": [nb, []]}
                        and predecessors[j][nb] == 1
                    )
                    inter = (
                        b["instructions"][p + 1 :]
                        + t["blocks"][str(nb)]["instructions"][:q]
                    )
                check(
                    not any(set(x) & {"Store", "Commit", "RuntimeEvent"} for x in inter)
                )
            # Only fold a stable word read when the transition cannot have
            # published another value to it before the last scalar store.
            commits_before = set()
            until = items[-1]
            todo = [t["entry_block_id"]]
            seen = set()
            while todo:
                bid = todo.pop()
                if bid in seen:
                    continue
                seen.add(bid)
                b = t["blocks"][str(bid)]
                prefix = b["instructions"]
                if bid == until[1]:
                    prefix = prefix[: until[2]]
                else:
                    todo.extend(successors(b["terminator"]))
                commits_before.update(
                    home(x["Commit"][1]) for x in prefix if "Commit" in x
                )
            expr = merge(j, [i["Store"][3] for _, _, _, i in items])
            for last, tmp, part in staged:
                extras.append(f"U{size} {tmp}=0;")
                after[id(last)] = after.get(id(last), "") + tmp + "=" + part + ";"
            for _, _, _, i in items:
                replace[id(i)] = ""
            replace[id(items[-1][-1])] = f"w{a}={expr};"
            print(
                "merged",
                size,
                "lanes,",
                len(staged),
                "producer groups",
                file=sys.stderr,
            )
        except (Skip, KeyError):
            continue
    return replace, after, extras
