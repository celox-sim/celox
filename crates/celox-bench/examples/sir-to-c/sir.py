"""Checks shared by the benchmark generator and the optional packing pass."""


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def width(unit, reg):
    kind, spec = next(iter(unit["register_map"][str(reg)].items()))
    require(kind in ("Bit", "Logic"), f"register type {kind}")
    return spec["width"]


def unpack(data):
    return int.from_bytes(bytes(data), "little")


def instructions(unit):
    for block in unit["blocks"].values():
        yield from block["instructions"]


def successors(term):
    if "Jump" in term:
        return [term["Jump"][0]]
    if "Branch" in term:
        return [term["Branch"][k][0] for k in ("true_block", "false_block")]
    require(term == "Return" or "Error" in term, f"terminator {str(term)[:60]}")
    return []


def block_order(unit):
    """Topological order places all stores before a join that commits them."""
    order = []
    # Each sparse store reserves one slot, so it may execute at most once per edge.
    active = set()
    done = set()

    def walk(block):
        if block in done:
            return
        require(block not in active, "loops in a transition or observation")
        active.add(block)
        for succ in successors(unit["blocks"][str(block)]["terminator"]):
            walk(succ)
        active.remove(block)
        done.add(block)
        order.append(unit["blocks"][str(block)])

    walk(unit["entry_block_id"])
    return reversed(order)
