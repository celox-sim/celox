"""Recognize a free-running clock by executing its startup and one period."""

from sir import instructions, require, unpack, width


def clock_trace(t, slots, clock, home, prop, units, delay_codes):
    # Evaluate the delayed process until a two-step periodic state is proven.
    addr = {k: home(slots[k]) for k in ("resume", "delay", "status")}
    require(
        slots["const_delays"] and slots["kind"] == "Regular" and not slots["assertion"],
        "expected a constant-delay clock process",
    )
    state = {x: 0 for x in [clock, *addr.values()]}

    def step():
        block = t["entry_block_id"]
        regs = {}
        wrote = []
        for _ in range(len(t["blocks"]) + 1):
            b = t["blocks"][str(block)]
            require(not b["params"], "clock block parameters")
            for i in b["instructions"]:
                op, v = next(iter(i.items()))
                if op == "Store":
                    k, o, w, x, _, _ = v
                    require(
                        k["region"] == 0
                        and o == {"Static": 0}
                        and w == prop(k)["width"]
                        and home(k) in state,
                        "clock process writes non-clock state or partial signals",
                    )
                    state[home(k)] = regs[x]
                    wrote.append(home(k))
                    continue
                d = v[0]
                if op == "Load":
                    require(
                        v[2] == {"Static": 0} and v[1]["region"] == 0,
                        "clock process reads non-static state",
                    )
                    n = state[home(v[1])]
                elif op == "Imm":
                    require(not unpack(v[1]["mask"]), "clock process uses unknown bits")
                    n = unpack(v[1]["payload"])
                elif op == "Slice":
                    n = regs[v[1]] >> v[2]
                elif op == "Unary":
                    n = regs[v[2]]
                    if v[1] == "BitNot":
                        n = ~n
                    elif v[1] == "LogicNot":
                        n = int(not n)
                    else:
                        require(
                            v[1] in ("Ident", "ToTwoState"),
                            "unsupported clock expression",
                        )
                else:
                    raise ValueError(f"clock instruction {op}")
                regs[d] = n & ((1 << width(t, d)) - 1)
            term = b["terminator"]
            if term == "Return":
                require(
                    state[addr["delay"]] > 0 and state[addr["status"]] in delay_codes,
                    "clock must suspend for a positive delay",
                )
                return wrote.count(clock)
            if "Jump" in term:
                block = term["Jump"][0]
            else:
                sw = term["Switch"]
                block = next(
                    (
                        c["target"]
                        for c in sw["cases"]
                        if unpack(c["value"]) == regs[sw["selector"]]
                    ),
                    sw["default"],
                )
        raise ValueError("clock did not suspend")

    require(step() == 0, "clock must start low and suspend before toggling")
    base = state.copy()
    require(
        step() == 1
        and state[clock] == 1
        and base[addr["delay"]] == state[addr["delay"]],
        "expected a periodic clock rising edge",
    )
    require(step() == 1 and state == base, "expected a periodic clock falling edge")
    require(
        not (
            set(addr.values())
            & {
                home(i["Load"][1])
                for u in units
                for i in instructions(u)
                if "Load" in i
            }
        )
        - {addr["status"]},
        "process state read from a transition",
    )
    return base
