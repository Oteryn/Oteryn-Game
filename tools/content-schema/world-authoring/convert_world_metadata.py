#!/usr/bin/env python3
"""Convert pinned CrystalServer world metadata into Oteryn content families.

Writes teleport Transitions (content/world/transitions/) plus the committed capture
summary; each teleport `object` is the canonical A12 key of its item id: the Item key when
the id has an Item record (the runtime follows the 4.6 routed_to pointer), else the WO-2
WorldObject or Terrain catalogue key, else the run fails closed. The source is OTS_HYPOTHESIS_ONLY migration
evidence: only normalized facts are written, never map bytes. Cities and Regions are owned
by area-authoring; Terrain, objects and placements are out of scope.

A few teleports live in CrystalServer step-in scripts instead of map attributes (the New
Haven vocation forcefield). `SCRIPT_TELEPORTS` pins each one with its script's sha256; the
run verifies the script still registers that tile and teleports to that destination, and
writes the Transition under the `crystalserver/script-step-in-teleport` namespace.

    python convert_world_metadata.py --crystal-root /path/to/crystalserver [--check]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from collections.abc import Callable
from pathlib import Path

import otbm_reader

ROOT = Path(__file__).resolve().parents[3]
HERE = Path(__file__).resolve().parent
SUMMARY = HERE / "samples/source-capture-v1.json"
ITEM_DEFINITIONS = "content/items/definitions"
ITEM_KEY = re.compile(r"^oteryn:item\.tibia\.i([1-9][0-9]*)$")

MAP_NAMESPACE = "crystalserver/map-item-position"
SCRIPT_NAMESPACE = "crystalserver/script-step-in-teleport"
# Teleports a pinned step-in script performs on a map tile that carries no destination.
SCRIPT_TELEPORTS = (
    {
        "from": (32538, 32514, 7),
        "item": 37001,
        "path": "data-global/scripts/quests/newhaven/movement_select_vocation.lua",
        "sha256": "1d44beffed174b6b3025f0fd4fc00393725445e3bb1a6729a633d9f891ac563b",
        "to": (32544, 32515, 7),
    },
)
SOURCE = {
    "evidence": "OtsHypothesisOnly",
    "files": [
        {
            "path": "data-global/world/world.otbm",
            "sha256": "dcb735549bd11de526c4bd441bbf62e4490efbb60ff7aa334530f1692345d8d7",
        },
        *(
            {"path": path, "sha256": sha256}
            for path, sha256 in sorted(
                {(s["path"], s["sha256"]) for s in SCRIPT_TELEPORTS}
            )
        ),
    ],
    "ref": "summer-update",
    "repository": "zimbadev/crystalserver",
    "revision": "00ce02a57ca5a12e48f32a3476e37471167e4c3f",
    "source_key": "oteryn:source.crystalserver",
}
OTBM = "data-global/world/world.otbm"
COORDINATE_FRAME = "global-target-2026-09-27"
REVISION = "definition-r1"
SHARD_SIZE = 500
MAX_FLOOR = 15
UNSET = (0, 0, 0)
CATALOGUES = ("content/world/objects", "content/world/terrain")
GENERATOR = "tools/content-schema/world-authoring/convert_world_metadata.py"
CLASSIC_QUEST_CAPTURE = (
    "tools/content-schema/world-authoring/samples/classic-quest-placements.json"
)

WARRENS_DESCRIPTOR = (
    "tools/content-schema/world-authoring/samples/drift-watch-warrens.json"
)
WARRENS_PORTAL_SCHEMA = "OTERYN_DRIFT_WATCH_WARRENS/v1"
WARRENS_PORTAL_NAMESPACE = "oteryn/drift-watch-warrens-portal"
WARRENS_PORTAL_SOURCE = "oteryn:source.oteryn_authored"
WARRENS_PORTAL_ITEM = 1949
QUARRY_PORTAL_NAMESPACE = "oteryn/drift-watch-quarry-portal"
CISTERN_PORTAL_CAPTURE = "siltglass_cistern_teleports"
CISTERN_PORTAL_NAMESPACE = "oteryn/authored-map-item-position"
CISTERN_PORTAL_SOURCE = "oteryn:source.siltglass_cistern"
AUTHORED_PORTAL_OWNERS = {
    WARRENS_PORTAL_NAMESPACE: WARRENS_PORTAL_SOURCE,
    QUARRY_PORTAL_NAMESPACE: WARRENS_PORTAL_SOURCE,
    CISTERN_PORTAL_NAMESPACE: CISTERN_PORTAL_SOURCE,
}
AUTHORED_PORTAL_NAMESPACES = tuple(AUTHORED_PORTAL_OWNERS)

FAMILIES = {
    "Area.HuntingPlace": {
        "dir": "content/world/areas/hunting-places",
        "stem": "hunting-places",
        "schema": "OTERYN_AREA_AUTHORING_SHARD/v1",
    },
    "Area.Island": {
        "dir": "content/world/areas/islands",
        "stem": "islands",
        "schema": "OTERYN_AREA_AUTHORING_SHARD/v1",
    },
    "Transition.Teleport": {
        "dir": "content/world/transitions",
        "stem": "teleports",
        "schema": "OTERYN_TRANSITION_AUTHORING_SHARD/v1",
    },
}


class ConvertError(Exception):
    pass


def canonical(value) -> bytes:
    text = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return (text + "\n").encode()


def slug(text: str) -> str:
    value = "_".join(re.findall(r"[a-z0-9]+", text.lower()))
    if not value or len(value) > 64:
        raise ConvertError(f"{text!r} has no production slug")
    return value


def ref(family: str, key: str) -> dict:
    return {"family": family, "key": key, "revision": REVISION}


def position(x: int, y: int, z: int) -> dict:
    return {"coordinate_frame": COORDINATE_FRAME, "floor": z, "x": x, "y": y}


def binding(family: str, key: str, namespace: str, external_id: str) -> dict:
    return {
        "disposition": "EXACT",
        "external_id": external_id,
        "identity_namespace": namespace,
        "source_key": SOURCE["source_key"],
        "source_revision": SOURCE["revision"],
        "target": ref(family, key),
    }


def committed_keys(root: Path, family: str, namespace: str) -> dict[str, str]:
    """Source id -> key already committed for `namespace`, read from the family shards."""
    directory = root / FAMILIES[family]["dir"]
    index = directory / "index.json"
    if not index.is_file():
        return {}
    found: dict[str, str] = {}
    for shard in json.loads(index.read_text(encoding="utf-8")).get("shards", []):
        shard_doc = json.loads((root / shard).read_text(encoding="utf-8"))
        for record in shard_doc["records"]:
            for row in record["source_bindings"]:
                if row["identity_namespace"] == namespace:
                    found[row["external_id"]] = row["target"]["key"]
    return found


def assign_keys(
    sources: list[tuple[str, str]], committed: dict[str, str], prefix: str, family: str
) -> dict[str, str]:
    """Stable identity: reuse the committed key per source id; mint a slug only for new ids.

    `sources` is (source id, display name). Every committed key stays reserved, so a new id
    can never take over an existing identity; a slug collision fails closed.
    """
    taken = set(committed.values())
    keys = {}
    for source_id, name in sources:
        if source_id in committed:
            keys[source_id] = committed[source_id]
    for source_id, name in sources:
        if source_id in keys:
            continue
        key = f"{prefix}{slug(name)}"
        if key in taken:
            raise ConvertError(
                f"{family}: new source id {source_id} collides with {key}"
            )
        taken.add(key)
        keys[source_id] = key
    return keys


def unique(records: list[dict], family: str) -> list[dict]:
    records.sort(key=lambda r: r["declaration"]["identity"]["key"])
    keys = [r["declaration"]["identity"]["key"] for r in records]
    if len(set(keys)) != len(keys):
        raise ConvertError(f"{family}: duplicate keys")
    return records


def in_map(facts, x: int, y: int, z: int) -> bool:
    return 0 <= x < facts.width and 0 <= y < facts.height and 0 <= z <= MAX_FLOOR


def item_keys(root: Path = ROOT) -> dict[int, str]:
    """Item id -> key for every Item record in content/items/definitions."""
    found: dict[int, str] = {}
    for shard in sorted((root / ITEM_DEFINITIONS).glob("items-*.json")):
        for record in json.loads(shard.read_text(encoding="utf-8"))["records"]:
            key = record["definition"]["identity"]["key"]
            match = ITEM_KEY.match(key)
            if match:
                found[int(match.group(1))] = key
    return found


def teleport_candidates(facts) -> tuple[list[dict], dict]:
    kept, rejected = [], {"unset_destination": 0, "destination_outside_map": 0}
    for tp in facts.teleports:
        if tp["to"] == UNSET:
            rejected["unset_destination"] += 1
        elif not in_map(facts, *tp["to"]):
            rejected["destination_outside_map"] += 1
        else:
            kept.append(tp)
    return kept, rejected


def catalogue_keys(root: Path = ROOT) -> dict[str, str]:
    """Record key -> family for the WO-2 WorldObject and Terrain catalogues."""
    found: dict[str, str] = {}
    for directory in CATALOGUES:
        for shard in sorted((root / directory).glob("*-*.json")):
            document = json.loads(shard.read_text(encoding="utf-8"))
            for record in document["records"]:
                found[record["identity"]["key"]] = document["family"]
    return found


def object_reference(item_id: int, catalogue: dict[str, str], items: dict[int, str]):
    """Canonical A12 key: the Item record first, else the WO-2 catalogue, else fail."""
    if item_id in items:
        return ref("Item", items[item_id])
    for family, key in (
        ("WorldObject", f"oteryn:world-object.tibia.i{item_id}"),
        ("Terrain", f"oteryn:terrain.tibia.i{item_id}"),
    ):
        if catalogue.get(key) == family:
            return ref(family, key)
    raise ConvertError(f"teleport item {item_id} has no Item record or catalogue key")


SCRIPT_POSITION = re.compile(
    r":position\(\s*Position\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)\s*\)"
)
SCRIPT_TELEPORT_TO = re.compile(
    r"teleportTo\(\s*Position\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)"
)


def verify_script(entry: dict, data: bytes | None) -> None:
    """Fail unless `data` is the pinned script of `entry` and still registers its tile
    and teleports to its destination."""
    if data is None:
        raise ConvertError(f"{entry['path']}: script teleport source is not loaded")
    if hashlib.sha256(data).hexdigest() != entry["sha256"]:
        raise ConvertError(f"{entry['path']}: sha256 differs from the pinned script")
    text = data.decode("utf-8")
    registered = {tuple(map(int, m)) for m in SCRIPT_POSITION.findall(text)}
    targets = {tuple(map(int, m)) for m in SCRIPT_TELEPORT_TO.findall(text)}
    if registered != {entry["from"]} or targets != {entry["to"]}:
        raise ConvertError(
            f"{entry['path']}: script no longer teleports {entry['from']} -> {entry['to']}"
        )
    if entry["from"] == entry["to"]:
        raise ConvertError(f"{entry['path']}: script teleport to its own tile")


def script_candidates(
    facts, blobs: dict[str, bytes], scripts=SCRIPT_TELEPORTS
) -> list[dict]:
    """The pinned script teleports, each verified against its script text and the map.

    The script gives the destination of a map teleport attribute left unset (0, 0, 0) on
    an item of the pinned id. A script that no longer registers the tile or teleports
    elsewhere, a position outside the map, or a tile without exactly that one unset
    attribute fails the run closed.
    """
    found = []
    for entry in scripts:
        verify_script(entry, blobs.get(entry["path"]))
        if not (in_map(facts, *entry["from"]) and in_map(facts, *entry["to"])):
            raise ConvertError(f"{entry['path']}: script teleport outside the map")
        on_tile = [tp for tp in facts.teleports if tp["from"] == entry["from"]]
        if [(tp["item"], tp["to"]) for tp in on_tile] != [(entry["item"], UNSET)]:
            raise ConvertError(
                f"{entry['path']}: script teleport tile {entry['from']} needs exactly one "
                f"unset teleport attribute of item {entry['item']}, has {on_tile}"
            )
        found.append(
            {
                "from": entry["from"],
                "item": entry["item"],
                "namespace": SCRIPT_NAMESPACE,
                "to": entry["to"],
            }
        )
    if len({c["from"] for c in found}) != len(found):
        raise ConvertError("two script teleports share a tile")
    return found


def teleports(
    candidates: list[dict],
    present: set,
    items: dict[int, str],
    rejected: dict,
    catalogue: dict[str, str],
):
    records = []
    rejected["destination_tile_absent"] = 0
    families = {"Item": 0, "Terrain": 0, "WorldObject": 0}
    ordinal: dict[tuple, int] = {}
    for tp in sorted(
        candidates,
        key=lambda t: (t["from"][2], t["from"][1], t["from"][0], t["item"], t["to"]),
    ):
        if tp["to"] not in present:
            if "namespace" in tp:
                raise ConvertError(
                    f"script teleport destination {tp['to']} has no tile"
                )
            rejected["destination_tile_absent"] += 1
            continue
        x, y, z = tp["from"]
        n = ordinal[tp["from"]] = ordinal.get(tp["from"], 0) + 1
        key = f"oteryn:transition.teleport.x{x}_y{y}_z{z}" + (f"_{n}" if n > 1 else "")
        declaration = {
            "from": position(x, y, z),
            "identity": {"key": key, "revision": REVISION},
            "kind": "Transition",
            "to": position(*tp["to"]),
            "transition_kind": "teleport",
        }
        declaration["object"] = object_reference(tp["item"], catalogue, items)
        families[declaration["object"]["family"]] += 1
        records.append(
            {
                "declaration": declaration,
                "source_bindings": [
                    binding(
                        "Transition",
                        key,
                        tp.get("namespace", MAP_NAMESPACE),
                        f"{x},{y},{z}:{tp['item']}" + (f"#{n}" if n > 1 else ""),
                    )
                ],
            }
        )
    return unique(records, "Transition.Teleport"), families


def shard_files(
    family: str, records: list[dict], source: dict = SOURCE, generator: str = GENERATOR
) -> dict[str, bytes]:
    spec = FAMILIES[family]
    out, shards = {}, []
    for index, start in enumerate(range(0, len(records), SHARD_SIZE)):
        chunk = records[start : start + SHARD_SIZE]
        end = start + len(chunk) - 1
        path = f"{spec['dir']}/{spec['stem']}-{start:05d}-{end:05d}.json"
        shards.append(path)
        out[path] = canonical(
            {
                "family": family,
                "records": chunk,
                "schema": spec["schema"],
                "shard": {
                    "count": len(chunk),
                    "end": end,
                    "index": index,
                    "start": start,
                },
            }
        )
    out[f"{spec['dir']}/index.json"] = canonical(
        {
            "coordinate_frame": COORDINATE_FRAME,
            "family": family,
            "generator": generator,
            "population_state": "POPULATED",
            "record_count": len(records),
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "shard_size": SHARD_SIZE,
            "shards": shards,
            "source": source,
        }
    )
    return out


def authored_portals(
    root: Path,
    extent: dict,
    descriptor: str,
    schema: str,
    namespace: str,
    portal_floors: tuple[tuple[int, int], ...],
    *,
    validate: Callable[[dict], None] | None = None,
) -> tuple[list[dict], dict | None]:
    """Read first-party transitions from a bounded terrain descriptor."""
    path = root / descriptor
    if not path.is_file():
        return [], None
    raw = path.read_bytes()
    try:
        document = json.loads(raw)
    except (UnicodeError, json.JSONDecodeError) as error:
        raise ConvertError(f"{descriptor}: unreadable descriptor") from error
    if (
        not isinstance(document, dict)
        or document.get("schema") != schema
        or document.get("basis") != "ORIGINAL_OTERYN"
        or document.get("portal_item") != WARRENS_PORTAL_ITEM
        or not isinstance(document.get("portals"), list)
        or len(document["portals"]) != len(portal_floors)
    ):
        raise ConvertError(f"{descriptor}: wrong scope or count for original portals")
    if validate is not None:
        try:
            validate(document)
        except ValueError as error:
            raise ConvertError(f"{descriptor}: {error}") from error
    revision = hashlib.sha256(raw).hexdigest()
    rows = []
    cells = set()
    for portal, floors in zip(document["portals"], portal_floors, strict=True):
        if not isinstance(portal, dict) or set(portal) != {"from", "to"}:
            raise ConvertError(f"{descriptor}: malformed portal")
        for edge, floor in zip(("from", "to"), floors, strict=True):
            point = portal[edge]
            if (
                not isinstance(point, list)
                or len(point) != 3
                or any(type(axis) is not int for axis in point)
                or not 0 <= point[0] < min(extent["width"], 65536)
                or not 0 <= point[1] < min(extent["height"], 65536)
                or point[2] != floor
                or tuple(point) in cells
            ):
                raise ConvertError(f"{descriptor}: invalid or overlapping {edge} cell")
            cells.add(tuple(point))
        x, y, z = portal["from"]
        key = f"oteryn:transition.teleport.x{x}_y{y}_z{z}"
        rows.append(
            {
                "declaration": {
                    "from": position(x, y, z),
                    "identity": {"key": key, "revision": REVISION},
                    "kind": "Transition",
                    "object": ref("Item", f"oteryn:item.tibia.i{WARRENS_PORTAL_ITEM}"),
                    "to": position(*portal["to"]),
                    "transition_kind": "teleport",
                },
                "source_bindings": [
                    {
                        "disposition": "EXACT",
                        "external_id": f"{x},{y},{z}:{WARRENS_PORTAL_ITEM}",
                        "identity_namespace": namespace,
                        "source_key": WARRENS_PORTAL_SOURCE,
                        "source_revision": revision,
                        "target": ref("Transition", key),
                    }
                ],
            }
        )
    return rows, {
        "basis": document["basis"],
        "path": descriptor,
        "sha256": revision,
    }


def cistern_portals(root: Path, extent: dict) -> tuple[list[dict], dict | None]:
    from quarry_cistern import DESCRIPTOR, transition

    descriptor = DESCRIPTOR.relative_to(ROOT).as_posix()
    path = root / descriptor
    if not path.is_file():
        return [], None
    raw = path.read_bytes()
    try:
        document = json.loads(raw)
        x, y, z = document["origin"]
        quarry = document["quarry"]
        qz = quarry["z"]
        seam = quarry["seam"]
        access_x, access_y = seam["ingress_z10"][-1]
        return_x, return_y = seam["return_z10"][0]
        access = (access_x, access_y, qz)
        return_pad = (return_x, return_y, qz)
        pads = [
            (x + dx, y + dy, z)
            for dx, dy in (document["pads"]["access"], document["pads"]["return"])
        ]
    except (IndexError, KeyError, TypeError, ValueError) as error:
        raise ConvertError(f"{descriptor}: malformed Cistern portal source") from error
    if (
        (qz, z) != (10, 11)
        or any(
            type(px) is not int
            or type(py) is not int
            or type(floor) is not int
            or not 0 <= px < min(extent["width"], 65536)
            or not 0 <= py < min(extent["height"], 65536)
            for px, py, floor in (access, return_pad, *pads)
        )
        or len({access, return_pad, *pads}) != 4
        or [(*access[:2], z), (*return_pad[:2], z)] != pads
    ):
        raise ConvertError(f"{descriptor}: invalid Cistern portal anchors")
    revision = hashlib.sha256(raw).hexdigest()
    portal = ref("Item", f"oteryn:item.tibia.i{WARRENS_PORTAL_ITEM}")
    rows = []
    for source, target in ((access, pads[0]), (pads[1], return_pad)):
        declaration = transition(source, target, portal)
        sx, sy, sz = source
        rows.append(
            {
                "declaration": declaration,
                "source_bindings": [
                    {
                        "disposition": "EXACT",
                        "external_id": f"{sx},{sy},{sz}:{WARRENS_PORTAL_ITEM}",
                        "identity_namespace": CISTERN_PORTAL_NAMESPACE,
                        "source_key": CISTERN_PORTAL_SOURCE,
                        "source_revision": revision,
                        "target": ref("Transition", declaration["identity"]["key"]),
                    }
                ],
            }
        )
    return rows, {"basis": "ORIGINAL_OTERYN", "path": descriptor, "sha256": revision}


def authored_portal_sources(root: Path, extent: dict):
    from drift_watch_quarry import DESCRIPTOR, SCHEMA, validate_return_portal

    return {
        "drift_watch_warrens_teleports": authored_portals(
            root,
            extent,
            WARRENS_DESCRIPTOR,
            WARRENS_PORTAL_SCHEMA,
            WARRENS_PORTAL_NAMESPACE,
            ((7, 8), (8, 7)),
        ),
        "drift_watch_quarry_teleports": authored_portals(
            root,
            extent,
            DESCRIPTOR,
            SCHEMA,
            QUARRY_PORTAL_NAMESPACE,
            ((10, 9),),
            validate=validate_return_portal,
        ),
        CISTERN_PORTAL_CAPTURE: cistern_portals(root, extent),
    }


def transition_outputs(
    records: list[dict], summary: dict, root: Path, items: dict
) -> dict[str, bytes]:
    sources = {
        (pos["x"], pos["y"], pos["floor"])
        for row in records
        for pos in [row["declaration"]["from"]]
    }
    for name, (authored, pin) in authored_portal_sources(root, summary["map"]).items():
        if pin is None:
            if name in summary:
                raise ConvertError(f"{name}: retained authored descriptor missing")
            continue
        if (
            items.get(WARRENS_PORTAL_ITEM)
            != f"oteryn:item.tibia.i{WARRENS_PORTAL_ITEM}"
        ):
            raise ConvertError(
                "Authored portal needs the canonical Item 1949 definition"
            )
        if name == CISTERN_PORTAL_CAPTURE:
            for row in authored:
                target = row["declaration"]["to"]
                if (target["x"], target["y"], target["floor"]) in sources:
                    raise ConvertError(
                        f"{name}: inert landing conflicts with a retained transition"
                    )
        for row in authored:
            source = row["declaration"]["from"]
            cell = (source["x"], source["y"], source["floor"])
            if cell in sources:
                raise ConvertError(
                    f"{name}: portal source conflicts with a retained transition: {cell}"
                )
            sources.add(cell)
        records.extend(authored)
        summary[name] = pin
    family = "Transition.Teleport"
    unique(records, family)
    summary["families"][family] = len(records)
    counts = {"Item": 0, "Terrain": 0, "WorldObject": 0}
    for record in records:
        counts[record["declaration"]["object"]["family"]] += 1
    summary["teleport_object_families"] = counts
    out = shard_files(family, records, summary["source"])
    out[str(SUMMARY.relative_to(ROOT))] = canonical(summary)
    return out


def authored_teleport_rows(root: Path, catalogue: dict, items: dict):
    import authored_teleport_placements as authored

    capture, digest = authored.capture(root)
    if capture is None:
        return [], None
    revision = capture["revision"]
    records = []
    for row in capture["placements"]:
        x, y, z = row["position"]
        item = row["appearance"]
        key = f"oteryn:transition.teleport.x{x}_y{y}_z{z}"
        carrier = object_reference(item, catalogue, items)
        if carrier != ref("Item", f"oteryn:item.tibia.i{item}"):
            raise ConvertError(f"{key}: authored teleport requires a canonical Item")
        records.append(
            {
                "declaration": {
                    "from": position(x, y, z),
                    "identity": {"key": key, "revision": REVISION},
                    "kind": "Transition",
                    "object": carrier,
                    "to": position(*row["attributes"]["teleport"]),
                    "transition_kind": "teleport",
                },
                "source_bindings": [
                    {
                        **binding(
                            "Transition", key, authored.NAMESPACE, f"{x},{y},{z}:{item}"
                        ),
                        "source_key": authored.SOURCE_KEY,
                        "source_revision": revision,
                    }
                ],
            }
        )
    return unique(records, "authored teleports"), {
        "path": authored.CAPTURE,
        "sha256": digest,
        "revision": revision,
    }


def mount_authored_teleports(root, records, summary, catalogue, items):
    from authored_teleport_placements import NAMESPACE, SOURCE

    authored, proof = authored_teleport_rows(root, catalogue, items)
    resident = [
        row
        for row in records
        if row["source_bindings"][0]["identity_namespace"] == NAMESPACE
    ]
    if resident and resident != authored:
        raise ConvertError("resident authored teleports differ from their source")
    if proof is not None:
        if not resident:
            records.extend(authored)
        summary[SOURCE] = proof


def classic_quest_teleports(
    raw: bytes,
    records: list[dict],
    summary: dict,
    catalogue: dict,
    items: dict,
    root: Path,
) -> dict[str, bytes]:
    """Reconcile the same Crystal startup destinations as the B3 placement overlay."""
    capture = json.loads(raw)

    def xyz(value):
        return value["x"], value["y"], value["floor"]

    positions = {xyz(row["declaration"]["from"]): row for row in records}
    for row in capture["placements"]:
        target = row.get("attributes", {}).get("teleport")
        if target is None:
            continue
        x, y, z = row["position"]
        key = f"oteryn:transition.teleport.x{x}_y{y}_z{z}"
        item = row["appearance"]
        declaration = {
            "from": position(x, y, z),
            "identity": {"key": key, "revision": REVISION},
            "kind": "Transition",
            "object": object_reference(item, catalogue, items),
            "to": position(*target),
            "transition_kind": "teleport",
        }
        previous = positions.get((x, y, z))
        if previous is not None:
            if previous["declaration"] != declaration:
                raise ConvertError(f"classic quest teleport disagrees at {(x, y, z)}")
            continue
        exact = binding("Transition", key, MAP_NAMESPACE, f"{x},{y},{z}:{item}")
        exact["source_revision"] = capture["revision"]
        record = {"declaration": declaration, "source_bindings": [exact]}
        records.append(record)
        positions[(x, y, z)] = record
    mount_authored_teleports(root, records, summary, catalogue, items)
    summary["classic_quest_teleports"] = {
        "path": CLASSIC_QUEST_CAPTURE,
        "sha256": hashlib.sha256(raw).hexdigest(),
        "revision": capture["revision"],
    }
    return transition_outputs(records, summary, root, items)


def retained_portal_tiles(root, positions):
    import world_region_codec as codec

    if not positions:
        return set()
    directory = Path("content/world/placements")
    index = json.loads((root / directory / "index.json").read_bytes())
    published = {row["path"] for row in index["regions"]}
    regions = {}
    for x, y, z in positions:
        regions.setdefault((z, x // 256, y // 256), set()).add((x, y, z))
    present = set()
    for region, wanted in regions.items():
        path = directory / codec.region_name(*region)
        if path.as_posix() in published:
            z, rx, ry, sectors = codec.decode_region((root / path).read_bytes())
            if (z, rx, ry) != region:
                raise ConvertError(f"startup teleport region mismatch at {path}")
            present.update(
                (x, y, z)
                for _, tiles in sectors
                for x, y, *_ in tiles
                if (x, y, z) in wanted
            )
    missing = positions - present
    if missing:
        raise ConvertError(f"startup teleport has no tile at {sorted(missing)}")
    return present


def retained_classic_quest_teleports(root: Path) -> dict[str, bytes]:
    from crystal_traversal import donor_transitions

    metadata = json.loads((root / "content/world/transitions/index.json").read_bytes())
    summary = json.loads((root / SUMMARY.relative_to(ROOT)).read_bytes())
    previous_revision = summary.get("classic_quest_teleports", {}).get("revision")
    if previous_revision == metadata["source"]["revision"]:
        raise ConvertError("ambiguous retained portal provenance; rebuild from Crystal")
    traversal = donor_transitions()
    records = [
        record
        for shard in metadata["shards"]
        for record in json.loads((root / shard).read_bytes())["records"]
        if not any(
            AUTHORED_PORTAL_OWNERS.get(row["identity_namespace"]) == row["source_key"]
            for row in record["source_bindings"]
        )
        and (
            record == traversal.get(record["declaration"]["identity"]["key"])
            or not any(
                row["identity_namespace"] == MAP_NAMESPACE
                and row["source_revision"] == previous_revision
                for row in record["source_bindings"]
            )
        )
    ]
    capture = (root / CLASSIC_QUEST_CAPTURE).read_bytes()
    positions = set()
    for row in json.loads(capture)["placements"]:
        target = row.get("attributes", {}).get("teleport")
        if target is not None:
            positions.update((tuple(row["position"]), tuple(target)))
    retained_portal_tiles(root, positions)
    items = item_keys(root)
    placement_index = json.loads(
        (root / "content/world/placements/index.json").read_bytes()
    )
    placement_source = placement_index.get("source", {})
    # Retained conversion may run with a fixture Transition index that shares
    # the donor revision. Only a pinned map source owns the entrance replacement.
    if (
        metadata["source"]["revision"] == SOURCE["revision"]
        and placement_source.get("revision") == SOURCE["revision"]
        and SOURCE["files"][0] in placement_source.get("files", [])
    ):
        import maior_domus_lobby_portals

        maior_domus_lobby_portals.patch_transitions(records, items)
    return classic_quest_teleports(
        capture,
        records,
        summary,
        catalogue_keys(root),
        items,
        root,
    )


def read_source(crystal_root: Path) -> dict[str, bytes]:
    blobs = {}
    for row in SOURCE["files"]:
        data = (crystal_root / row["path"]).read_bytes()
        if hashlib.sha256(data).hexdigest() != row["sha256"]:
            raise ConvertError(f"{row['path']}: sha256 differs from the pinned source")
        blobs[row["path"]] = data
    return blobs


def build(
    blobs: dict[str, bytes], root: Path = ROOT, scripts=SCRIPT_TELEPORTS
) -> dict[str, bytes]:
    otbm = blobs[OTBM]
    facts = otbm_reader.read(otbm)
    if facts.unknown_item_attrs:
        raise ConvertError(
            f"unknown OTBM item attributes: {dict(facts.unknown_item_attrs)}"
        )
    candidates, rejected = teleport_candidates(facts)
    scripted = script_candidates(facts, blobs, scripts)
    # a script destination replaces the unset attribute of its tile
    rejected["unset_destination"] -= len(scripted)
    probe = {tp["to"] for tp in candidates + scripted}
    from quest_chest_bindings import CAPTURES, return_transition_rows, selections

    returns = {}
    if (root / CAPTURES).is_dir():
        selected, _, _ = selections(root)
        returns = selected["teleport"]
    overlay_tiles = set(returns)
    overlay_tiles.update(row["teleport"] for row in returns.values())
    capture_path = root / CLASSIC_QUEST_CAPTURE
    capture = capture_path.read_bytes() if capture_path.is_file() else None
    if capture is not None:
        for row in json.loads(capture)["placements"]:
            target = row.get("attributes", {}).get("teleport")
            if target is not None:
                overlay_tiles.update((tuple(row["position"]), tuple(target)))
    if any(not in_map(facts, *tile) for tile in overlay_tiles):
        raise ConvertError("startup teleport outside the map")
    present = otbm_reader.read(otbm, probe=probe | overlay_tiles).present
    missing = overlay_tiles - present
    if missing:
        raise ConvertError(f"startup teleport has no tile at {sorted(missing)}")
    items, catalogue = item_keys(root), catalogue_keys(root)
    tp_records, object_families = teleports(
        candidates + scripted, present, items, rejected, catalogue
    )
    for record in return_transition_rows(returns, items, catalogue, present):
        tp_records.append(record)
        object_families[record["declaration"]["object"]["family"]] += 1
    summary = {
        "families": {"Transition.Teleport": len(tp_records)},
        "map": {
            "floors": [0, MAX_FLOOR],
            "height": facts.height,
            "otbm_version": facts.version,
            "tiles": facts.tiles,
            "width": facts.width,
        },
        "not_imported": {
            "teleports": rejected,
            "waypoints": len(facts.waypoints),
        },
        "schema": "OTERYN_WORLD_METADATA_SOURCE_CAPTURE/v1",
        "script_teleports": len(scripted),
        "source": source_of(scripts),
        "teleport_object_families": object_families,
    }
    if hashlib.sha256(otbm).hexdigest() == SOURCE["files"][0]["sha256"]:
        import crystal_traversal

        tp_records = crystal_traversal.patch_transitions(tp_records)
        import maior_domus_lobby_portals

        maior_domus_lobby_portals.patch_transitions(tp_records, items)
        crystal_traversal.transition_capture(summary, tp_records)
    if capture is not None:
        return classic_quest_teleports(
            capture, tp_records, summary, catalogue, items, root
        )
    return transition_outputs(tp_records, summary, root, items)


def source_of(scripts=SCRIPT_TELEPORTS) -> dict:
    """SOURCE with exactly the script files `scripts` reads (all of them by default)."""
    otbm = [row for row in SOURCE["files"] if row["path"] == OTBM]
    rows = sorted({(s["path"], s["sha256"]) for s in scripts})
    return {
        **SOURCE,
        "files": otbm + [{"path": path, "sha256": sha256} for path, sha256 in rows],
    }


def generated_extras(out: dict[str, bytes], root: Path = ROOT) -> list[str]:
    """Generator-owned shards on disk that this run no longer generates.

    Owned means the family's own `<stem>-NNNNN-NNNNN.json` names in a directory whose index
    this run writes; the index and any other file are never touched.
    """
    extras = []
    for spec in FAMILIES.values():
        if f"{spec['dir']}/index.json" not in out:
            continue
        pattern = re.compile(rf"^{re.escape(spec['stem'])}-\d{{5}}-\d{{5}}\.json$")
        directory = root / spec["dir"]
        for path in sorted(directory.iterdir() if directory.is_dir() else []):
            relative = f"{spec['dir']}/{path.name}"
            if pattern.fullmatch(path.name) and relative not in out:
                extras.append(relative)
    return extras


def apply(out: dict[str, bytes], check: bool, root: Path = ROOT) -> int:
    """Check or write `out`; both report and (in write mode) delete extra owned shards."""
    stale = [
        path
        for path, data in out.items()
        if not (root / path).is_file() or (root / path).read_bytes() != data
    ]
    extras = generated_extras(out, root)
    if check:
        for path in stale:
            print(f"STALE {path}", file=sys.stderr)
        for path in extras:
            print(f"EXTRA {path}", file=sys.stderr)
        return 1 if stale or extras else 0
    for path in stale:
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        (root / path).write_bytes(out[path])
    for path in extras:
        (root / path).unlink()
    print(f"wrote {len(stale)} of {len(out)} files, removed {len(extras)}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--crystal-root", type=Path)
    source.add_argument("--classic-quest-overlay", action="store_true")
    parser.add_argument("--check", action="store_true", help="fail instead of writing")
    args = parser.parse_args()
    try:
        out = (
            retained_classic_quest_teleports(ROOT)
            if args.classic_quest_overlay
            else build(read_source(args.crystal_root))
        )
    except (ConvertError, otbm_reader.OtbmError, OSError) as error:
        print(f"FAIL {error}", file=sys.stderr)
        return 1
    return apply(out, args.check)


if __name__ == "__main__":
    raise SystemExit(main())
