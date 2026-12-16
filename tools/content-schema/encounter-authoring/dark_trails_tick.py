"""Generate the Dark Trails creature-think rule from the pinned Crystal sources."""
import argparse
import hashlib
import json
from pathlib import Path
import re

REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
SCRIPT = "data-global/scripts/quests/dark_trails/creaturescripts_think_the_ravager_heal.lua"
CLOCK = "src/creatures/creature.hpp"


def read_source(root, path, digest):
    raw = (root / path).read_bytes()
    if hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError(f"pinned Crystal source changed: {path}")
    return raw.decode()


def generate(root):
    source = read_source(root, SCRIPT, "967d532201c82e23114ff9c27cae02cf5fba121fa9fa34670a67be24c4364b96")
    clock = read_source(root, CLOCK, "df14779052a582d1fc4202ffb788d23310bd9d71ef50452a8bb9175c2b9c1fb6")
    minimum, maximum = map(int, re.search(r"math.random\((\d+), (\d+)\)", source).groups())
    whole, fraction = map(int, re.search(r"hp < (\d+)\.(\d{2})", source).groups())
    return [{
        "creature": "oteryn:creature.the_ravager",
        "key": "oteryn:ability.dark_trails.ravager_rune_heal",
        "source": f"zimbadev/crystalserver@{REVISION}:{SCRIPT}:3-17",
        "item_id": int(re.search(r"getItemById\((\d+)\)", source)[1]),
        "interval_us": 1000 * int(re.search(r"EVENT_CREATURE_THINK_INTERVAL = (\d+)", clock)[1]),
        "health_below_basis_points": whole * 100 + fraction,
        "minimum": minimum,
        "maximum": maximum,
        "speech": re.search(r'creature:say\("([^"]+)"', source)[1],
    }]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crystal_source", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    path = Path(__file__).resolve().parents[3] / "content/encounters/bosses/creature-tile-heals.json"
    output = json.dumps(generate(args.crystal_source), indent=2, sort_keys=True) + "\n"
    if args.check:
        if path.read_text() != output:
            raise SystemExit("creature tile heal content drift")
    else:
        path.write_text(output)
