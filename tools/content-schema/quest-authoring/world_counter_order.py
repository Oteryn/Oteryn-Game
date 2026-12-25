"""Order credited-kills definitions by the Rust `CounterKind::ALL` positions.

The World counter loader indexes definitions by kind position, so every generator that
rewrites credited-kills.json must emit them in that order. The order is read from
crates/gameplay/world-change/src/counter.rs instead of being copied here.
"""

import functools
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
COUNTER = ROOT / "crates/gameplay/world-change/src/counter.rs"


@functools.cache
def counter_order():
    source = COUNTER.read_text()
    block = re.search(
        r"pub const ALL: \[Self; Self::COUNT\] = \[(.*?)\];", source, re.DOTALL
    )
    keys = dict(re.findall(r'Self::(\w+) => "([a-z0-9_]+)",', source))
    if block is None or not keys:
        raise SystemExit(f"{COUNTER}: CounterKind::ALL or CounterKind::key not found")
    variants = re.findall(r"Self::(\w+)", block.group(1))
    missing = [variant for variant in variants if variant not in keys]
    if missing:
        raise SystemExit(f"{COUNTER}: CounterKind::key has no arm for {missing}")
    return tuple(keys[variant] for variant in variants)


def ordered_definitions(definitions):
    """Return the definitions in CounterKind::ALL order.

    Thornfire credits come from thornfire-membership.json, so its definition has no kill
    sources and is added when absent.
    """
    if not any(d["key"] == "thornfire" for d in definitions):
        definitions = definitions + [
            {"key": "thornfire", "kind": "thornfire", "sources": []}
        ]
    order = counter_order()
    unknown = sorted(d["key"] for d in definitions if d["key"] not in order)
    if unknown:
        raise SystemExit(
            f"credited-kills definitions {unknown} are not CounterKind keys in {COUNTER}; "
            "add the kind to CounterKind::ALL first"
        )
    return sorted(definitions, key=lambda d: order.index(d["key"]))
