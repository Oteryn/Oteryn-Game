"""Admit the two Terrain bodies which quest map transforms reveal.

Crystal 201189f8 places them only through quest scripts, so no census shard owns
them. Every published fact is reread from the pinned official appearances.
"""

import argparse
import json

import activity_static

ROOT = activity_static.ROOT
SHARD = "content/world/terrain/terrain-09472-09473.json"
PLACEMENTS = "content/world/placements/index.json"
SOURCE = {
    "engine": "crystal",
    "profile": "data/items/appearances.dat",
    "repository": "zimbadev/crystalserver",
    "revision": "201189f871d23597b82caf88fd611454a2ddefb8",
}
# Item 32689 keeps its canonical Item identity; border 42676 has no Item.
KINDS = {32689: "ground", 42676: "border"}
ITEM_POINTERS = {32689}


def known(value):
    return {"state": "KNOWN", "value": value}


def record(identifier, appearances, members):
    if identifier not in members or identifier not in appearances:
        raise ValueError(f"missing official ground appearance {identifier}")
    flags = appearances[identifier]["flags"]
    kind = KINDS[identifier]
    speed = flags.get("bank.waypoints")
    color = flags.get("automap.color")
    if (
        flags.get("flags.unpass")
        or flags.get("flags.unsight")
        or (kind == "ground") != bool(speed)
    ):
        raise ValueError(f"appearance {identifier} is not the expected {kind}")
    fields = {
        "automap": ["appearance:flags.automap"],
        "blocks_sight": ["appearance:flags.unsight"],
        "client_projection": ["appearance:id"],
        "kind": ["converter:terrain_kind"],
        "walkable": ["appearance:flags.unpass"],
    }
    automap = {"shown": color is not None}
    if color is not None:
        automap["color"] = color
        fields["automap"].append("appearance:automap.color")
    provenance = {
        "fields": fields,
        "route": {"owner": "Terrain", "reason": kind},
        "source": dict(SOURCE),
        "source_item_id": identifier,
    }
    if identifier in ITEM_POINTERS:
        provenance["item_pointer"] = {
            "family": "Item",
            "key": f"oteryn:item.tibia.i{identifier}",
            "revision": "definition-r1",
        }
    result = {
        "identity": {
            "family": "Terrain",
            "key": f"oteryn:terrain.tibia.i{identifier}",
            "revision": "definition-r1",
        },
        "kind": known(kind),
        "walkable": known(True),
        "blocks_projectile": known(False),
        "blocks_sight": known(False),
        "floor_change": {"state": "UNKNOWN"},
        "automap": known(automap),
        "client_projection": known({"appearance_id": identifier}),
        "provenance": provenance,
    }
    if speed:
        result["ground_speed"] = known(speed)
        fields["ground_speed"] = ["appearance:bank.waypoints"]
    return result


def outputs(root=ROOT):
    appearances, members = activity_static.official_appearances(root)
    rows = [record(identifier, appearances, members) for identifier in sorted(KINDS)]
    index = json.loads((root / PLACEMENTS).read_bytes())
    # The border has no Item, so its placed palette row names this Terrain body.
    selected = [row for row in index["palette"] if row["source_item_id"] == 42676]
    if len(selected) != 1:
        raise ValueError("ground 42676 must have one stable palette position")
    selected[0].update(key="oteryn:terrain.tibia.i42676", provisional=False)
    return {
        PLACEMENTS: (
            json.dumps(index, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
            + "\n"
        ).encode(),
        SHARD: (
            json.dumps(
                {"family": "Terrain", "records": rows},
                sort_keys=True,
                separators=(",", ":"),
                ensure_ascii=False,
            )
            + "\n"
        ).encode(),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for name, raw in outputs().items():
        target = ROOT / name
        if args.check:
            if not target.exists() or target.read_bytes() != raw:
                raise SystemExit(f"stale quest transform ground: {name}")
        else:
            target.write_bytes(raw)
