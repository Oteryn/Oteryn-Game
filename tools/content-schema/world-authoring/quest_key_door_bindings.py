"""Capture selected pinned quest-route startup bindings without rewriting binary maps."""

import argparse
import hashlib
import json
import sys
import tarfile
from collections import Counter
from pathlib import Path

import world_region_codec as codec

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = (
    ROOT / "tools/content-schema/world-authoring/samples/quest-key-door-bindings.json"
)
CORPUS = (
    ROOT / "tools/content-schema/quest-authoring/samples/donor-source/corpus.tar.gz"
)
REVISION = "9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d"
# Crystal’s 3301/3302 coordinates retain ordinary two-form gates (12035).
# Only 3303/3304 have retained locked key-door appearances.
EXPECTED_COUNTS = {
    3303: 1,
    3304: 1,
    3800: 1,
    3801: 1,
    3802: 7,
    3899: 1,
    3940: 1,
    3980: 1,
}
SELECTED = {f"Storage.Quest.Key.ID{number}" for number in EXPECTED_COUNTS}
TABLE = "data-global/startup/tables/door_key.lua"
STORAGES = "data-global/lib/core/storages.lua"
sys.path.insert(0, str(ROOT / "tools/content-schema/quest-authoring"))
import lua_tables


def locked_appearances(registry):
    triples = registry["key_doors"]
    if not triples or any(
        not isinstance(row, list)
        or len(row) != 3
        or any(type(item) is not int or not 0 < item <= 0xFFFFFFFF for item in row)
        for row in triples
    ):
        raise ValueError("invalid key door triple")
    locked = [row[0] for row in triples]
    if locked != sorted(set(locked)):
        raise ValueError("key door locked ids must be unique and ascending")
    return set(locked)


def document():
    sources = []
    with tarfile.open(CORPUS) as archive:
        manifest = json.load(archive.extractfile("corpus-manifest.json"))

        def source(path):
            (row,) = [
                f
                for f in manifest["files"]
                if f["source"] == "crystalserver"
                and f["revision"] == REVISION
                and f["path"] == path
            ]
            raw = archive.extractfile(row["cache_path"]).read()
            if (
                hashlib.sha256(raw).hexdigest() != row["sha256"]
                or hashlib.sha1(
                    b"blob " + str(len(raw)).encode() + b"\0" + raw
                ).hexdigest()
                != row["git_blob_sha1"]
            ):
                raise ValueError("key door source digest mismatch")
            if not any(ref["path"] == path for ref in sources):
                sources.append(
                    {
                        k: row[k]
                        for k in (
                            "repository",
                            "revision",
                            "path",
                            "sha256",
                            "git_blob_sha1",
                        )
                    }
                )
            return raw.decode()

        blobs = {
            path: source(path)
            for path in (
                "data-global/startup/tables/teleport_item.lua",
                "data-global/startup/tables/door_level.lua",
                "data-global/startup/tables/tile_pick.lua",
            )
        }
        routes = []
        for path, group, action, selected in [
            (
                "data-global/startup/tables/teleport_item.lua",
                "TeleportItemAction",
                15005,
                {(32171, 32439, 7): 1930, (32172, 32439, 7): 1931},
            ),
            (
                "data-global/startup/tables/door_level.lua",
                "LevelDoorAction",
                1032,
                {(32510, 31956, 13): 1648},
            ),
            (
                "data-global/startup/tables/door_level.lua",
                "LevelDoorAction",
                1035,
                {(32475, 31946, 13): 1648},
            ),
            (
                "data-global/startup/tables/door_level.lua",
                "LevelDoorAction",
                1060,
                {(32483, 31722, 15): 5111},
            ),
            (
                "data-global/startup/tables/door_level.lua",
                "LevelDoorAction",
                1050,
                {(32212, 32435, 10): 1648},
            ),
            (
                "data-global/startup/tables/door_level.lua",
                "LevelDoorAction",
                1060,
                {(33085, 31650, 10): 5111},
            ),
            (
                "data-global/startup/tables/tile_pick.lua",
                "TilePickAction",
                101,
                {(33081, 31651, 11): 355},
            ),
        ]:
            fields = lua_tables.assignments(blobs[path], {group})[group]["fields"]
            (field,) = [f for f in fields if f["key"] == action]
            values = lua_tables.as_python(field["value"])
            values = values if isinstance(values, list) else [values]
            found = set()
            for value in values:
                positions = value["itemPos"]
                for position in (
                    positions if isinstance(positions, list) else [positions]
                ):
                    xyz = tuple(position[k] for k in "xyz")
                    if xyz in selected:
                        if value["itemId"] not in (False, selected[xyz]):
                            raise ValueError("quest route source item differs")
                        routes.append(
                            {
                                "position": list(xyz),
                                "item": selected[xyz],
                                "attribute": "action",
                                "value": action,
                                "source_path": path,
                                "source_line": field["line"],
                            }
                        )
                        found.add(xyz)
            if found != set(selected):
                raise ValueError("quest route source selector drift")
        table = lua_tables.assignments(source(TABLE), {"KeyDoorAction"})[
            "KeyDoorAction"
        ]
        storage = lua_tables.assignments(source(STORAGES), {"Storage"})["Storage"]
    for key in ("Quest", "Key"):
        storage = next(f["value"] for f in storage["fields"] if f["key"] == key)
    numbers = {f["key"]: (f["value"], f["line"]) for f in storage["fields"]}
    index = json.loads((ROOT / "content/world/placements/index.json").read_bytes())
    registry = json.loads((ROOT / "content/movement/doors.json").read_bytes())
    locked_ids = locked_appearances(registry)
    bindings = []
    for field in table["fields"]:
        expression = (
            field["key"].get("expr") if isinstance(field["key"], dict) else None
        )
        if expression not in SELECTED:
            continue
        number, storage_line = numbers[expression.rsplit(".", 1)[1]]
        group = lua_tables.as_python(field["value"])
        for position in group["itemPos"]:
            x, y, z = (position[k] for k in "xyz")
            (region,) = [
                r
                for r in index["regions"]
                if r["path"].endswith(codec.region_name(z, x // 256, y // 256))
            ]
            raw = (ROOT / region["path"]).read_bytes()
            if hashlib.sha256(raw).hexdigest() != region["sha256"]:
                raise ValueError("key door map digest mismatch")
            (tile,) = [
                tile
                for _, tiles in codec.decode_region(raw)[3]
                for tile in tiles
                if tile[:2] == (x, y)
            ]
            if tile[3] != 0:
                raise ValueError("key door is a House tile")
            (item,) = [
                index["palette"][i]["source_item_id"]
                for i, depth, _ in tile[-1]
                if depth == 0 and index["palette"][i]["source_item_id"] in locked_ids
            ]
            if group["itemId"] not in (False, item):
                raise ValueError("key door source item differs")
            bindings.append(
                {
                    "position": [x, y, z],
                    "item": item,
                    "attribute": "action",
                    "value": number,
                    "source_line": field["line"],
                    "storage_line": storage_line,
                    "map_path": region["path"],
                    "map_sha256": region["sha256"],
                }
            )
    if Counter(binding["value"] for binding in bindings) != EXPECTED_COUNTS:
        raise ValueError("key door capture incomplete")
    for binding in routes:
        x, y, z = binding["position"]
        (region,) = [
            r
            for r in index["regions"]
            if r["path"].endswith(codec.region_name(z, x // 256, y // 256))
        ]
        raw = (ROOT / region["path"]).read_bytes()
        if hashlib.sha256(raw).hexdigest() != region["sha256"]:
            raise ValueError("quest route map digest mismatch")
        (tile,) = [
            tile
            for _, tiles in codec.decode_region(raw)[3]
            for tile in tiles
            if tile[:2] == (x, y)
        ]
        matches = [
            attrs
            for palette, depth, attrs in tile[-1]
            if depth == 0
            and index["palette"][palette]["source_item_id"] == binding["item"]
        ]
        if tile[3] != 0 or len(matches) != 1:
            raise ValueError("quest route native item or House drift")
        binding.update(map_path=region["path"], map_sha256=region["sha256"])
        bindings.append(binding)
    return {
        "schema": 1,
        "classification": "OTS_HYPOTHESIS_ONLY",
        "sources": sources,
        "bindings": sorted(bindings, key=lambda row: row["position"]),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    raw = json.dumps(document(), indent=2, ensure_ascii=False) + "\n"
    if args.check:
        if OUTPUT.read_text() != raw:
            raise SystemExit("KEY_DOOR_BINDING_CAPTURE_DRIFT")
    else:
        OUTPUT.write_text(raw)
