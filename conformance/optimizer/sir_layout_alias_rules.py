"""Read state alias resolution after the physical layout filters its edges."""

import re

from typed_rules import PathReader, blocks

RUN = "apply_state_aliases"


def from_source(function, one, path):
    expected = """
fn apply_state_aliases<A: Copy + Eq + Hash>(
    offsets: &mut HashMap<A, usize>,
    aliases: &HashMap<A, A>,
) {
    let mut resolved = HashMap::default();
    let mut path = Vec::new();
    for &alias in aliases.keys() {
        let mut current = alias;
        let home = loop {
            let Some(&next) = aliases.get(&current) else {
                break offsets.get(&ROOT).copied();
            };
            if let Some(&home) = resolved.get(&LOOKUP) {
                break home;
            }
            resolved.insert(current, None);
            path.push(current);
            current = FOLLOW;
        };
        if let Some(offset) = home {
            for &address in &path {
                resolved.insert(MEMO, Some(offset));
                offsets.insert(PUBLISH, offset);
            }
        }
        path.clear();
    }
}
    """
    pattern = re.escape(re.sub(r"\s+", "", expected))
    for key in ("ROOT", "LOOKUP"):
        pattern = pattern.replace(key, r"(current|alias)")
    pattern = pattern.replace("FOLLOW", r"(next|alias)")
    for key in ("MEMO", "PUBLISH"):
        pattern = pattern.replace(key, r"(address|alias)")
    return one("^" + pattern + "$", function(path, RUN))


def from_mir(text):
    def normalize(line):
        for prefix in ("std::collections::", "std::option::", "std::vec::",
                       "std::slice::", "hash_map::"):
            line = line.replace(prefix, "")
        return line.replace("BuildHasherDefault<FxHasher>", "H")

    p = PathReader({k: normalize(t) for k, t in blocks(text, RUN).items()})
    p.normal("$resolved = <HashMap<A, Option<usize>, H> as Default>::default()")
    p.call("$path = Vec::<A>::new()")
    p.call("$keys = HashMap::<A, A, H>::keys(copy _2)")
    p.call("$first = <Keys<'_, A, A> as IntoIterator>::into_iter(move $keys)")
    p.block("$iter = move $first; goto -> @outer;")
    p.at("outer").call("$_it = &mut $iter; $key = <Keys<'_, A, A> as Iterator>::next(copy $_it)")
    p.block("$_d = discriminant($key); switchInt(move $_d) -> [0: @done, 1: @start, otherwise: @bad];")
    p.at("bad").block("unreachable;")
    p.at("start").block("$_ref = no_retag copy (($key as Some).0: &A); "
                        "$alias = copy (*$_ref); $current = copy $alias; goto -> @walk;")
    p.at("walk").call("$_k = &$current; $edge = HashMap::<A, A, H>::get::<A>(copy _2, copy $_k)")
    p.option("edge", "root", "edgeFound")
    p.at("root").call("$_m = &(*_1); $_k = &$rootKey; "
                      "$source = HashMap::<A, usize, H>::get::<A>(move $_m, copy $_k)")
    p.call("$home = Option::<&usize>::copied(move $source)")
    p.block("goto -> @apply;")
    p.at("edgeFound").call("$_r = no_retag copy (($edge as Some).0: &A); $next = copy (*$_r); "
                           "$_m = &$resolved; $_k = &$lookupKey; "
                           "$cached = HashMap::<A, Option<usize>, H>::get::<A>(move $_m, copy $_k)")
    p.option("cached", "mark", "reuse")
    p.at("reuse").block("$_r = no_retag copy (($cached as Some).0: &Option<usize>); "
                        "$_v = copy (*$_r); $home = copy $_v; goto -> @apply;")
    p.at("mark").call("$_m = &mut $resolved; $_k = copy $current; $_v = Option::<usize>::None; "
                      "$_old = HashMap::<A, Option<usize>, H>::insert(move $_m, move $_k, move $_v)")
    p.call("$_xs = &mut $path; $_k = copy $current; $_unit = Vec::<A>::push(move $_xs, move $_k)")
    p.block("$current = copy $follow; goto -> @walk;")

    p.at("apply").option("home", "reset", "write")
    p.at("write").call("$offset = copy (($home as Some).0: usize); $_p = &$path; "
                       "$members = <&Vec<A> as IntoIterator>::into_iter(move $_p)")
    p.block("$items = move $members; goto -> @inner;")
    p.at("inner").call("$_it = &mut $items; $item = <Iter<'_, A> as Iterator>::next(copy $_it)")
    p.block("$_d = discriminant($item); switchInt(move $_d) -> [0: @reset, 1: @entry, otherwise: @bad];")
    p.at("entry").call("$_r = no_retag copy (($item as Some).0: &A); $address = copy (*$_r); "
                       "$_m = &mut $resolved; $_v = Option::<usize>::Some(copy $offset); "
                       "$_old = HashMap::<A, Option<usize>, H>::insert(move $_m, copy $memoKey, move $_v)")
    p.call("$_old = HashMap::<A, usize, H>::insert(copy _1, copy $publishKey, copy $offset)")
    p.block("goto -> @inner;")
    p.at("reset").call("$_xs = &mut $path; $_unit = Vec::<A>::clear(move $_xs)")
    p.block("goto -> @outer;")
    p.at("done").call("_0 = const (); drop($path)")
    p.normal("drop($resolved)")
    p.block("return;")
    if p.seen != p.graph.keys():
        raise ValueError("unaccounted state alias blocks")

    def key(field, name):
        if p.bound[field] == p.bound[name]:
            return name
        if p.bound[field] == p.bound["alias"]:
            return "alias"
        raise ValueError(f"unexpected state alias operand for {field}")

    return (key("rootKey", "current"), key("lookupKey", "current"), key("follow", "next"),
            key("memoKey", "address"), key("publishKey", "address"))

def emit(data):
    root, lookup, follow, memo, publish = data
    return f"""
namespace Optimizer.Projected.StateAlias

abbrev Edges := Nat → Option Nat
abbrev Offsets := Nat → Option Nat

structure State where
  offset : Offsets
  resolved : Nat → Option (Option Nat)

def initial (offset : Offsets) : State := ⟨offset,fun _ => none⟩

def put {{α : Type}} (m : Nat → α) (k : Nat) (x : α) :=
  fun i => if i = k then x else m i

def mark (s : State) (k : Nat) : State :=
  {{s with resolved := put s.resolved k (some none)}}

def root (s : State) (_alias _current : Nat) := s.offset _{root}
def cached (s : State) (_alias _current : Nat) := s.resolved _{lookup}
def step (_alias _next : Nat) := _{follow}

def assign (_alias offset : Nat) (s : State) (_address : Nat) : State :=
  ⟨put s.offset _{publish} (some offset),
    put s.resolved _{memo} (some (some offset))⟩

def finish (alias : Nat) (path : List Nat) (s : State) : Option Nat → State
  | none => s
  | some h => path.foldl (assign alias h) s

/-- An exhausted walk is a separate outcome. A repeated key
    instead returns its cached result, possibly an unresolved cycle. -/
def walk (g : Edges) (alias : Nat) : Nat → List Nat → State → Nat → Option State
  | 0, _, _, _ => none
  | fuel+1, path, s, current =>
    match g current with
    | none => some (finish alias path s (root s alias current))
    | some next =>
      match cached s alias current with
      | some h => some (finish alias path s h)
      | none => walk g alias fuel (path ++ [current]) (mark s current) (step alias next)

def run (g : Edges) (offset : Offsets) (keys : List Nat) :=
  keys.foldl (fun out k => out.bind fun s => walk g k (keys.length+1) [] s k)
    (some (initial offset))

theorem alias_root : root (initial some) 1 3 = some 3 := by decide
theorem alias_cache : cached (mark (initial some) 3) 1 3 = some none := by decide
theorem alias_step : step 1 3 = 3 := by decide
theorem alias_memo : (assign 1 7 (initial some) 2).resolved 2 = some (some 7) := by decide
theorem alias_publish : (assign 1 7 (initial some) 2).offset 2 = some 7 := by decide
#print axioms alias_root
#print axioms alias_cache
#print axioms alias_step
#print axioms alias_memo
#print axioms alias_publish
end Optimizer.Projected.StateAlias
"""
