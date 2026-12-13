"""Extract daily world-change tile facts from the exact Crystal 201189f donor.

No binary donor map enters the production tree. Blob hashes and the supported attribute
subset are checked before the source positions/stacks are emitted as content data.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

from build_spider_nest import ROOT, append_layers, recipe
from otbm_reader import read_tiles

REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
PREFIX = "data-global/world/world_changes/"
BLOBS = {
    "fury_gates/abdendriel": "c41c56415e9b25caa04bf53c4cbb98fd775a2710",
    "fury_gates/ankrahmun": "d426bf442236303c41f258d6abccc85914252aed",
    "fury_gates/carlin": "15f3fc688b62823a374c033d36d339c892fd9d95",
    "fury_gates/darashia": "4e25939682431fd70573c8bb712067300098ec16",
    "fury_gates/edron": "3ad2c77ca4a26f8a09a777beb730c07f68fd840b",
    "fury_gates/kazordoon": "4a6e4386f29bedd3d6ce9982a5de01ea67d34560",
    "fury_gates/libertybay": "c9a57e0f45fe225d8a51c9a8d7f98710726786ce",
    "fury_gates/porthope": "2232ecbc988b575df858bd4b4a47c0bbe8f2b697",
    "fury_gates/thais": "a131dd8d0962a448e4e6a357d8eeb0d5fc951f78",
    "fury_gates/venore": "1922f21ab60638f031a404dcba69b5ac3bbeece1",
    "nightmare_isle/ankrahmun-north": "face78fff455469cb80f7abbf8c076ebd5a010cc",
    "nightmare_isle/darashia-north": "a2c6504edbfb8c916370dbf0601b9f9c0228e271",
    "nightmare_isle/darashia-west": "a052564e3bd875a980725061cf3701e8afb3097c",
    "oriental_trader/ankrahmun": "67e21ffe29a55a6e26c77cd89af8775c2db153ce",
    "oriental_trader/carlin": "fe85d7157bff87723cc6ec0bfaab2e3bb1e1d93d",
    "oriental_trader/libertybay": "07715b1ff95d035901d14a330a40d698ed20a62c",
}


def extract(donor: Path) -> dict:
    layers = []
    for key, expected in sorted(BLOBS.items()):
        path = PREFIX + key + ".otbm"
        raw = (donor / path).read_bytes()
        blob = hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
        if blob != expected:
            raise ValueError(f"{path}: donor blob differs from {REVISION}")
        tiles = []

        def tile(x, y, z, flags, house, zones, items, *, path=path, tiles=tiles):
            if house is not None or zones or len(items) > 64:
                raise ValueError(f"{path}: unsupported tile owner at {(x, y, z)}")
            entries = []
            for appearance, depth, attrs in items:
                if depth != 0 or set(attrs) - {4, 5, 15} or attrs.get(15, 0) != 0:
                    raise ValueError(
                        f"{path}: unsupported item attributes at {(x, y, z)}"
                    )
                entries.append([appearance, attrs.get(4), attrs.get(5)])
            tiles.append({"position": [x, y, z], "flags": flags, "entries": entries})

        facts = read_tiles(raw, tile)
        if facts.unknown_item_attrs or facts.unknown_tile_attrs:
            raise ValueError(f"{path}: unknown source attributes")
        tiles.sort(
            key=lambda row: (row["position"][2], row["position"][1], row["position"][0])
        )
        layers.append({"key": key, "source": path, "blob": blob, "tiles": tiles})
    return {
        "schema": "OTERYN_WORLD_CHANGE_LAYERS/v1",
        "source_revision": REVISION,
        "layers": layers,
    }


def river_layers(world_map: Path) -> list[dict]:
    """Extract the exact North Zao river footprint from the pinned base map."""
    raw = world_map.read_bytes()
    if hashlib.sha256(raw).hexdigest() != "c0549a4c94e1706861252a6cd7db7a3545cdd2f96259f405c5481e45d02a3f85":
        raise ValueError("River Runs Deep requires the pinned Crystal world.otbm")
    flowing = []

    def tile(x, y, z, flags, house, zones, items):
        if not (33400 <= x < 33500 and 31500 <= y < 31600 and z == 11
                and any(i == 13989 for i, _, _ in items)):
            return
        if house is not None or zones or any(
            depth or set(attrs) - {4, 5, 15} or attrs.get(15, 0)
            for _, depth, attrs in items
        ):
            raise ValueError(f"unsupported river tile at {(x, y, z)}")
        flowing.append({"position": [x, y, z], "flags": flags,
                        "entries": [[i, a.get(4), a.get(5)] for i, _, a in items]})

    read_tiles(raw, tile)
    if len(flowing) != 102:
        raise ValueError("River Runs Deep footprint differs from the qualified source")
    flowing.sort(key=lambda row: (row["position"][2], row["position"][1], row["position"][0]))
    dry = [{**row, "entries": [[231 if i == 13989 else i, a, u]
                               for i, a, u in row["entries"]]} for row in flowing]
    blob = hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
    return [{"key": "river_runs_deep/" + variant, "source": "data-global/world/world.otbm",
             "blob": blob, "tiles": tiles}
            | ({"successor_appearances": [13988]} if variant == "flowing" else {})
            for variant, tiles in [("dry", dry), ("flowing", flowing)]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--donor", type=Path)
    source.add_argument("--refresh-river", type=Path,
                        help="Refresh the river from world.otbm and retain other generated layers")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.donor:
        result = extract(args.donor)
        world_map = args.donor / "data-global/world/world.otbm"
    else:
        result = json.loads(args.out.read_text())
        world_map = args.refresh_river
    result["layers"] = sorted(
        [layer for layer in result["layers"] if not layer["key"].startswith("river_runs_deep/")]
        + river_layers(world_map), key=lambda layer: layer["key"],
    )
    args.out.parent.mkdir(parents=True, exist_ok=True)
    # One tile per line keeps the source geometry reviewable without a huge indentation tax.
    lines = [
        "{",
        '  "schema": ' + json.dumps(result["schema"]) + ",",
        '  "source_revision": ' + json.dumps(REVISION) + ",",
        '  "layers": [',
    ]
    for index, layer in enumerate(result["layers"]):
        lines.append(
            "    {"
            + ", ".join(
                json.dumps(k) + ": " + json.dumps(layer[k])
                for k in ("key", "source", "blob", "successor_appearances") if k in layer
            )
            + ', "tiles": ['
        )
        lines.extend(
            "      "
            + json.dumps(tile, separators=(",", ":"))
            + ("," if i + 1 < len(layer["tiles"]) else "")
            for i, tile in enumerate(layer["tiles"])
        )
        lines.append("    ]}" + ("," if index + 1 < len(result["layers"]) else ""))
    lines.extend(["  ]", "}", ""])
    args.out.write_bytes(append_layers("\n".join(lines).encode(), recipe(ROOT)))


if __name__ == "__main__":
    main()
