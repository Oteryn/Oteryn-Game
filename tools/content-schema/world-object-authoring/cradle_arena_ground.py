"""Admit the client-confirmed ground beneath Crystal's Cradle boss spawn."""

import argparse

import summer_ground

# Crystal the_monster_fight.lua:51-57 at 201189f8 and the Global room tile.
SHARD = "content/world/terrain/terrain-08888-08888.json"
NOTE = " Additionally one appearance-only Cradle arena ground record."


def outputs(root=summer_ground.ROOT):
    return summer_ground.outputs_for(root, {39948: 100}, SHARD, NOTE)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for name, raw in outputs().items():
        target = summer_ground.ROOT / name
        if args.check:
            if not target.exists() or target.read_bytes() != raw:
                raise SystemExit(f"stale Cradle arena ground: {name}")
        else:
            target.write_bytes(raw)
