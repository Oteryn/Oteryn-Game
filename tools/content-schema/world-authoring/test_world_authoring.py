"""Fixture tests for the OTBM reader, the metadata converter and the validator."""

from __future__ import annotations

import gzip
import hashlib
import json
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import convert_hunting_places as hunting
import convert_world_metadata as convert
import drift_watch_quarry as quarry
import fandom_hunting_snapshot as snapshot_tool
import otbm_reader
import validate_world_metadata as validate

TELEPORT_ITEM = 1949  # has an Item record in content/items/definitions
SCRIPT_PATH = "data-global/scripts/fixture_forcefield.lua"


def script_text(start=(1003, 1001, 7), end=(1002, 1002, 7)) -> bytes:
    return (
        "local forcefield = MoveEvent()\n"
        "function forcefield.onStepIn(creature, item, position, fromPosition)\n"
        f"\tcreature:teleportTo(Position({end[0]}, {end[1]}, {end[2]}))\n"
        "end\n"
        f"forcefield:position(Position({start[0]}, {start[1]}, {start[2]}))\n"
        "forcefield:register()\n"
    ).encode()


def script_entry(
    data: bytes, start=(1003, 1001, 7), end=(1002, 1002, 7), item=TELEPORT_ITEM
):
    """A SCRIPT_TELEPORTS row pinning `data`; by default the unset teleport of
    `script_map`."""
    return {
        "from": start,
        "item": item,
        "path": SCRIPT_PATH,
        "sha256": hashlib.sha256(data).hexdigest(),
        "to": end,
    }


def escape(payload: bytes) -> bytes:
    out = bytearray()
    for byte in payload:
        if byte in (0xFD, 0xFE, 0xFF):
            out.append(0xFD)
        out.append(byte)
    return bytes(out)


def node(kind: int, props: bytes = b"", *children: bytes) -> bytes:
    return b"\xfe" + bytes([kind]) + escape(props) + b"".join(children) + b"\xff"


def string(text: str) -> bytes:
    return struct.pack("<H", len(text)) + text.encode("latin-1")


# These synthetic maps have no donor startup selectors. Keep their capture
# explicit so production builds still require every committed row.
QUEST_ACCESS_INPUT = {
    "tools/content-schema/world-authoring/samples/quest-access-bindings.json": b'{"bindings": []}\n',
    "tools/content-schema/world-authoring/samples/qready2-chest-bindings.json": b'{"bindings": []}\n',
}


def fixture_map(extra_houses=(), extra_areas=()) -> bytes:
    """One town, one house (id 0xFE forces escaping) with a door, two teleports.

    `extra_houses` adds one plain tile per additional house id; `extra_areas` appends raw
    tile-area nodes.
    """
    door = node(6, struct.pack("<H", 1234) + bytes([14, 3]))
    teleport = node(
        6,
        struct.pack("<H", TELEPORT_ITEM)
        + bytes([8])
        + struct.pack("<HHB", 1002, 1002, 7),
    )
    unset = node(
        6, struct.pack("<H", TELEPORT_ITEM) + bytes([8]) + struct.pack("<HHB", 0, 0, 0)
    )
    area = node(
        4,
        struct.pack("<HHB", 1000, 1000, 7),
        node(14, bytes([1, 1]) + struct.pack("<I", 0xFE), door),
        node(
            14,
            bytes([2, 1])
            + struct.pack("<I", 0xFE)
            + bytes([9])
            + struct.pack("<H", 100),
        ),
        node(5, bytes([1, 3]), teleport, unset),
        node(5, bytes([2, 2]) + bytes([3]) + struct.pack("<I", 0)),
        *(
            node(14, bytes([10 + i, 1]) + struct.pack("<I", house_id))
            for i, house_id in enumerate(extra_houses)
        ),
    )
    towns = node(
        12,
        b"",
        node(
            13,
            struct.pack("<I", 7)
            + string("Test Town")
            + struct.pack("<HHB", 1001, 1001, 7),
        ),
    )
    waypoints = node(
        15, b"", node(16, string("wp") + struct.pack("<HHB", 1000, 1000, 7))
    )
    map_data = node(
        2, bytes([1]) + string("fixture"), area, *extra_areas, towns, waypoints
    )
    return b"\x00\x00\x00\x00" + node(
        0, struct.pack("<IHHII", 4, 2048, 2048, 3, 57), map_data
    )


def script_map() -> bytes:
    """The fixture map plus a tile (1003, 1001, 7) whose teleport has an unset destination."""
    unset = node(
        6, struct.pack("<H", TELEPORT_ITEM) + bytes([8]) + struct.pack("<HHB", 0, 0, 0)
    )
    area = node(4, struct.pack("<HHB", 1000, 1000, 7), node(5, bytes([3, 1]), unset))
    return fixture_map(extra_areas=(area,))


def add_areas(
    root: Path, catalogue=(("WorldObject", TELEPORT_ITEM),), items=()
) -> None:
    """Fixture stand-ins for the AREAS-1 city records, WO-2 catalogue and Item records."""
    files = {
        "content/world/areas/cities/areas-00000-00000.json": {
            "areas": [
                {
                    "identity": {
                        "key": "oteryn:content.area.city.test_town",
                        "revision": "definition-r1",
                    },
                    "kind": "city",
                    "name": "Test Town",
                }
            ],
            "schema": "OTERYN_AREA_AUTHORING/candidate-1",
        }
    }
    directories = {
        "WorldObject": ("objects", "world-object"),
        "Terrain": ("terrain", "terrain"),
    }
    for family, (directory, prefix) in directories.items():
        ids = [item for name, item in catalogue if name == family]
        if ids:
            files[f"content/world/{directory}/{directory}-00000-00000.json"] = {
                "family": family,
                "records": [
                    {
                        "identity": {
                            "family": family,
                            "key": f"oteryn:{prefix}.tibia.i{item}",
                            "revision": "definition-r1",
                        }
                    }
                    for item in ids
                ],
                "schema": "OTERYN_AREA_AUTHORING/candidate-1",
            }
    if items:
        files["content/items/definitions/items-00000-00000.json"] = {
            "family": "Item",
            "records": [
                {
                    "definition": {
                        "identity": {
                            "family": "Item",
                            "key": f"oteryn:item.tibia.i{item}",
                            "revision": "definition-r1",
                        }
                    }
                }
                for item in items
            ],
        }
    for path, document in files.items():
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        (root / path).write_bytes(convert.canonical(document))


class ReaderTest(unittest.TestCase):
    def test_reads_towns_houses_teleports_and_escaped_bytes(self):
        for raw in (fixture_map(), gzip.compress(fixture_map())):
            facts = otbm_reader.read(raw)
            self.assertEqual(
                (facts.version, facts.width, facts.height, facts.tiles),
                (4, 2048, 2048, 4),
            )
            self.assertEqual(
                facts.towns,
                [{"town_id": 7, "name": "Test Town", "temple": (1001, 1001, 7)}],
            )
            self.assertEqual(
                facts.waypoints, [{"name": "wp", "position": (1000, 1000, 7)}]
            )
            house = facts.houses[0xFE]
            self.assertEqual(
                (house.tiles, house.bbox, house.doors),
                (2, [1001, 1001, 1002, 1001], [(1001, 1001, 7, 3)]),
            )
            self.assertEqual(
                [tp["to"] for tp in facts.teleports], [(1002, 1002, 7), (0, 0, 0)]
            )
            self.assertFalse(facts.unknown_item_attrs)

    def test_probe_reports_only_present_positions(self):
        facts = otbm_reader.read(fixture_map(), probe={(1002, 1002, 7), (5, 5, 7)})
        self.assertEqual(facts.present, {(1002, 1002, 7)})

    def test_rejects_truncated_and_foreign_files(self):
        with self.assertRaises(otbm_reader.OtbmError):
            otbm_reader.read(fixture_map()[:-3])
        with self.assertRaises(otbm_reader.OtbmError):
            otbm_reader.read(b"not a map at all")


class ConvertAndValidateTest(unittest.TestCase):
    def pin_scripts(self, entries):
        """The scripted teleports the validator compares the committed records against."""
        patch = mock.patch.object(validate, "SCRIPT_TELEPORTS", entries)
        patch.start()
        self.addCleanup(patch.stop)

    def setUp(self):
        blobs = {
            "data-global/world/world.otbm": fixture_map(),
        }
        self.root = Path(tempfile.mkdtemp())
        self.pin_scripts(())
        add_areas(self.root)
        self.out = convert.build(blobs, self.root, scripts=())
        for path, data in self.out.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_bytes(data)
        data = snapshot_tool.canonical(
            snapshot_tool.build_snapshot(PAGES, "2026-09-29")
        )
        (self.root / hunting.SNAPSHOT).parent.mkdir(parents=True, exist_ok=True)
        (self.root / hunting.SNAPSHOT).write_bytes(data)
        for path, blob in hunting.build(data, self.root).items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_bytes(blob)

    def tearDown(self):
        shutil.rmtree(self.root)

    def shard(self, family):
        return json.loads(
            (
                self.root
                / f"{validate.FAMILIES[family][0]}/{validate.FAMILIES[family][1]}-00000-00000.json"
            ).read_text()
        )

    def rewrite(self, family, shard):
        path = (
            self.root
            / f"{validate.FAMILIES[family][0]}/{validate.FAMILIES[family][1]}-00000-00000.json"
        )
        path.write_text(validate.canonical(shard), encoding="utf-8")

    def test_fixture_converts_to_valid_families(self):
        self.assertEqual(validate.validate(self.root), [])
        summary = json.loads(self.out[str(convert.SUMMARY.relative_to(convert.ROOT))])
        self.assertEqual(summary["families"], {"Transition.Teleport": 1})
        self.assertEqual(
            summary["teleport_object_families"],
            {"Item": 0, "Terrain": 0, "WorldObject": 1},
        )
        self.assertEqual(summary["not_imported"]["teleports"]["unset_destination"], 1)
        teleport = self.shard("Transition.Teleport")["records"][0]["declaration"]
        self.assertEqual(
            teleport["identity"]["key"], "oteryn:transition.teleport.x1001_y1003_z7"
        )
        self.assertEqual(
            teleport["object"],
            {
                "family": "WorldObject",
                "key": f"oteryn:world-object.tibia.i{TELEPORT_ITEM}",
                "revision": "definition-r1",
            },
        )

    def test_overlaid_teleport_shards_match_index(self):
        capture = self.root / convert.CLASSIC_QUEST_CAPTURE
        capture.parent.mkdir(parents=True, exist_ok=True)
        capture.write_bytes((convert.ROOT / convert.CLASSIC_QUEST_CAPTURE).read_bytes())
        with self.assertRaisesRegex(convert.ConvertError, "outside the map"):
            convert.build({convert.OTBM: fixture_map()}, self.root, scripts=())
        portal = {
            "position": [1001, 1001, 7],
            "appearance": TELEPORT_ITEM,
            "attributes": {"teleport": [1002, 1002, 7]},
        }
        document = {"placements": [portal], "revision": "fixture-revision"}
        capture.write_bytes(convert.canonical(document))
        out = convert.build({convert.OTBM: fixture_map()}, self.root, scripts=())
        directory = "content/world/transitions/"
        index = directory + "index.json"
        self.assertEqual(
            {path for path in out if path.startswith(directory) and path != index},
            set(json.loads(out[index])["shards"]),
        )

        convert.apply(out, False, self.root)
        self.assertEqual(json.loads(out[index])["record_count"], 2)
        import world_region_codec as codec

        sx, sy = codec.sector_key(1001, 1001)
        sector = codec.encode_sector_tiles(
            sx,
            sy,
            [
                (1001, 1001, 0, 0, [], []),
                (1002, 1002, 0, 0, [], []),
            ],
        )
        region = self.root / "content/world/placements" / codec.region_name(7, 3, 3)
        region.parent.mkdir(parents=True, exist_ok=True)
        (region.parent / "index.json").write_bytes(
            convert.canonical(
                {
                    "regions": [{"path": region.relative_to(self.root).as_posix()}],
                }
            )
        )
        region.write_bytes(
            codec.encode_region(7, 3, 3, {(sy % 8) * 8 + sx % 8: sector})
        )
        self.assertEqual(convert.retained_classic_quest_teleports(self.root), out)
        portal["attributes"]["teleport"] = [1000, 1000, 7]
        capture.write_bytes(convert.canonical(document))
        with self.assertRaisesRegex(convert.ConvertError, "no tile"):
            convert.retained_classic_quest_teleports(self.root)
        capture.write_bytes(convert.canonical({**document, "placements": []}))
        fresh = convert.build({convert.OTBM: fixture_map()}, self.root, scripts=())
        self.assertEqual(json.loads(fresh[index])["record_count"], 1)
        self.assertEqual(convert.retained_classic_quest_teleports(self.root), fresh)

    def test_classic_portal_requires_present_tiles_and_resolved_object(self):
        capture = self.root / convert.CLASSIC_QUEST_CAPTURE
        capture.parent.mkdir(parents=True, exist_ok=True)
        for start, end, appearance, error in (
            ([1000, 1000, 7], [1002, 1002, 7], TELEPORT_ITEM, "no tile"),
            ([1001, 1001, 7], [1000, 1000, 7], TELEPORT_ITEM, "no tile"),
            ([1001, 1001, 7], [1002, 1002, 7], 999, "no Item record"),
        ):
            portal = {
                "position": start,
                "appearance": appearance,
                "attributes": {"teleport": end},
            }
            capture.write_bytes(
                convert.canonical({"placements": [portal], "revision": "fixture"})
            )
            with (
                self.subTest(portal=portal),
                self.assertRaisesRegex(convert.ConvertError, error),
            ):
                convert.build({convert.OTBM: fixture_map()}, self.root, scripts=())

    def test_fibula_return_requires_a_destination_tile_and_canonical_object(self):
        import quest_chest_bindings as chests

        (self.root / chests.CAPTURES).mkdir(parents=True, exist_ok=True)
        row = {"appearance": TELEPORT_ITEM, "teleport": (1000, 1000, 7)}
        selected = {"teleport": {(1001, 1001, 7): row}}
        with mock.patch.object(chests, "selections", return_value=(selected, [], [])):
            with self.assertRaisesRegex(convert.ConvertError, "no tile"):
                convert.build({convert.OTBM: fixture_map()}, self.root, scripts=())
            row.update(appearance=999, teleport=(1002, 1002, 7))
            with self.assertRaisesRegex(convert.ConvertError, "no Item record"):
                convert.build({convert.OTBM: fixture_map()}, self.root, scripts=())

    def teleport_object(self, catalogue, items=()):
        with tempfile.TemporaryDirectory() as empty:
            add_areas(Path(empty), catalogue, items)
            out = convert.build(
                {"data-global/world/world.otbm": fixture_map()}, Path(empty), scripts=()
            )
        (path,) = [
            p for p in out if p.startswith("content/world/transitions/teleports-")
        ]
        return json.loads(out[path])["records"][0]["declaration"]["object"]

    def test_teleport_object_uses_the_canonical_key_of_its_id(self):
        item_key = f"oteryn:item.tibia.i{TELEPORT_ITEM}"
        for catalogue in (
            (),
            (("Terrain", TELEPORT_ITEM),),
            (("WorldObject", TELEPORT_ITEM),),
        ):
            item = self.teleport_object(catalogue, (TELEPORT_ITEM,))
            self.assertEqual((item["family"], item["key"]), ("Item", item_key))
        terrain = self.teleport_object((("Terrain", TELEPORT_ITEM),))
        self.assertEqual(
            (terrain["family"], terrain["key"]),
            ("Terrain", f"oteryn:terrain.tibia.i{TELEPORT_ITEM}"),
        )
        self.assertEqual(convert.item_keys()[TELEPORT_ITEM], item_key)

    def test_teleport_object_fails_closed_without_any_key(self):
        with self.assertRaises(convert.ConvertError):
            self.teleport_object(())

    def test_rejects_teleport_object_that_is_not_the_canonical_key(self):
        shard = self.shard("Transition.Teleport")
        item_key = f"oteryn:item.tibia.i{TELEPORT_ITEM}"
        # No Item record in the fixture: the catalogue key is canonical, an Item key is not.
        shard["records"][0]["declaration"]["object"] = {
            "family": "Item",
            "key": item_key,
            "revision": "definition-r1",
        }
        self.rewrite("Transition.Teleport", shard)
        self.assertTrue(
            any("must be the canonical key" in e for e in validate.validate(self.root))
        )
        # With an Item record the catalogue key is no longer canonical.
        add_areas(self.root, (("WorldObject", TELEPORT_ITEM),), (TELEPORT_ITEM,))
        shard["records"][0]["declaration"]["object"] = {
            "family": "WorldObject",
            "key": f"oteryn:world-object.tibia.i{TELEPORT_ITEM}",
            "revision": "definition-r1",
        }
        self.rewrite("Transition.Teleport", shard)
        self.assertTrue(
            any("must be the canonical key" in e for e in validate.validate(self.root))
        )
        shard["records"][0]["declaration"]["object"] = {
            "family": "WorldObject",
            "key": "oteryn:world-object.tibia.i99999",
            "revision": "definition-r1",
        }
        self.rewrite("Transition.Teleport", shard)
        self.assertTrue(
            any("must be the canonical key" in e for e in validate.validate(self.root))
        )

    def test_check_reports_and_write_removes_extra_generated_shards(self):
        directory = self.root / "content/world/transitions"
        extra = directory / "teleports-00500-00999.json"
        extra.write_text("{}\n")
        other = directory / "notes.json"
        other.write_text("{}\n")
        self.assertEqual(
            convert.generated_extras(self.out, self.root),
            ["content/world/transitions/teleports-00500-00999.json"],
        )
        self.assertEqual(convert.apply(self.out, True, self.root), 1)
        self.assertTrue(extra.exists())
        self.assertEqual(convert.apply(self.out, False, self.root), 0)
        self.assertFalse(extra.exists())
        self.assertTrue(other.exists())
        self.assertEqual(convert.apply(self.out, True, self.root), 0)

    def test_conversion_is_deterministic(self):
        blobs = {
            "data-global/world/world.otbm": fixture_map(),
        }
        with tempfile.TemporaryDirectory() as empty:
            add_areas(Path(empty))
            self.assertEqual(convert.build(blobs, Path(empty), scripts=()), self.out)

    def script_build(self, entry, data, root=None):
        blobs = {"data-global/world/world.otbm": script_map(), entry["path"]: data}
        return convert.build(blobs, root or self.root, scripts=(entry,))

    def test_script_teleport_becomes_a_transition_of_its_own_namespace(self):
        data = script_text()
        add_areas(self.root, (), (TELEPORT_ITEM,))
        entry = script_entry(data)
        out = self.script_build(entry, data)
        self.assertEqual(convert.apply(out, False, self.root), 0)
        self.pin_scripts((entry,))
        self.assertEqual(validate.validate(self.root), [])
        summary = json.loads(out[str(convert.SUMMARY.relative_to(convert.ROOT))])
        self.assertEqual(summary["families"], {"Transition.Teleport": 2})
        self.assertEqual(summary["script_teleports"], 1)
        # the fixture's own unset teleport stays excluded, the scripted one is imported
        self.assertEqual(summary["not_imported"]["teleports"]["unset_destination"], 1)
        self.assertEqual(
            [row["path"] for row in summary["source"]["files"]],
            ["data-global/world/world.otbm", SCRIPT_PATH],
        )
        (record,) = [
            r
            for path in json.loads(
                (self.root / "content/world/transitions/index.json").read_text()
            )["shards"]
            for r in json.loads((self.root / path).read_text())["records"]
            if r["source_bindings"][0]["identity_namespace"] == convert.SCRIPT_NAMESPACE
        ]
        declaration = record["declaration"]
        self.assertEqual(
            declaration["identity"]["key"], "oteryn:transition.teleport.x1003_y1001_z7"
        )
        self.assertEqual(
            (declaration["from"]["x"], declaration["to"]["y"]), (1003, 1002)
        )
        self.assertEqual(
            declaration["object"]["key"], f"oteryn:item.tibia.i{TELEPORT_ITEM}"
        )
        self.assertEqual(
            record["source_bindings"][0]["external_id"], f"1003,1001,7:{TELEPORT_ITEM}"
        )
        # the validator ties the record count to the capture
        summary["script_teleports"] = 0
        (self.root / convert.SUMMARY.relative_to(convert.ROOT)).write_bytes(
            convert.canonical(summary)
        )
        self.assertTrue(
            any("script teleport count" in e for e in validate.validate(self.root))
        )
        summary["script_teleports"] = 1
        (self.root / convert.SUMMARY.relative_to(convert.ROOT)).write_bytes(
            convert.canonical(summary)
        )
        self.assertEqual(validate.validate(self.root), [])
        # each scripted record is compared with its exact pinned entry
        for drift in (
            {**entry, "to": (1001, 1002, 7)},
            {**entry, "from": (1001, 1001, 7)},
            {**entry, "item": entry["item"] + 1},
            {**entry, "sha256": "0" * 64},
            {**entry, "path": "data-global/scripts/other.lua"},
        ):
            self.pin_scripts((drift,))
            self.assertTrue(
                any(
                    "scripted teleport" in e or "pinned script" in e
                    for e in validate.validate(self.root)
                ),
                drift,
            )

    def test_script_teleport_fails_closed(self):
        add_areas(self.root, (), (TELEPORT_ITEM,))
        data = script_text()
        cases = {
            "not loaded": (script_entry(data), None),
            "sha256 differs": (script_entry(data), data + b"\n"),
            # the script moved its tile or its destination
            "no longer teleports": (
                script_entry(script_text(end=(1001, 1001, 7))),
                script_text(end=(1001, 1001, 7)),
            ),
            # the tile also has a real destination, or no teleport attribute at all
            "needs exactly one unset": (
                script_entry(script_text(start=(1001, 1003, 7)), start=(1001, 1003, 7)),
                script_text(start=(1001, 1003, 7)),
            ),
            "has \\[\\]": (
                script_entry(script_text(start=(1002, 1001, 7)), start=(1002, 1001, 7)),
                script_text(start=(1002, 1001, 7)),
            ),
            # another item id than the unset attribute's
            "of item 100,": (script_entry(data, item=100), data),
            "outside the map": (
                script_entry(script_text(end=(4000, 1, 7)), end=(4000, 1, 7)),
                script_text(end=(4000, 1, 7)),
            ),
            "has no tile": (
                script_entry(script_text(end=(1500, 1500, 7)), end=(1500, 1500, 7)),
                script_text(end=(1500, 1500, 7)),
            ),
        }
        for message, (entry, data) in cases.items():
            with (
                self.subTest(message),
                self.assertRaisesRegex(convert.ConvertError, message),
            ):
                blobs = {"data-global/world/world.otbm": script_map()}
                if data is not None:
                    blobs[entry["path"]] = data
                convert.build(blobs, self.root, scripts=(entry,))

    def test_pinned_script_teleport_is_the_new_haven_forcefield(self):
        (entry,) = convert.SCRIPT_TELEPORTS
        self.assertEqual(
            (entry["from"], entry["item"], entry["to"]),
            ((32538, 32514, 7), 37001, (32544, 32515, 7)),
        )
        self.assertIn(
            {"path": entry["path"], "sha256": entry["sha256"]},
            convert.SOURCE["files"],
        )
        self.assertEqual(convert.source_of(), convert.SOURCE)

    def test_rejects_stray_file_in_family_directory(self):
        (self.root / "content/world/transitions/extra.json").write_text("{}\n")
        self.assertTrue(
            any("files other than" in e for e in validate.validate(self.root))
        )

    def test_rejects_schema_violation_and_non_canonical_bytes(self):
        shard = self.shard("Transition.Teleport")
        shard["records"][0]["declaration"]["from"]["floor"] = 16
        self.rewrite("Transition.Teleport", shard)
        path = self.root / "content/world/transitions/index.json"
        path.write_text(path.read_text() + " ")
        errors = validate.validate(self.root)
        self.assertTrue(any("schema" in e for e in errors))
        self.assertTrue(any("not canonical" in e for e in errors))

    def test_rejects_authored_teleport_binding_outside_source_bindings(self):
        for family in ("Area.HuntingPlace", "Transition.Teleport"):
            with self.subTest(family=family):
                directory, _, _ = validate.FAMILIES[family]
                index = json.loads((self.root / directory / "index.json").read_bytes())
                path = self.root / index["shards"][0]
                original = path.read_bytes()
                shard = json.loads(original)
                record = shard["records"][0]
                record["authored_teleport_binding"] = {
                    "disposition": "EXACT",
                    "external_id": "1001,1001,7:1949",
                    "identity_namespace": "oteryn-authored/teleport-position",
                    "source_key": "oteryn:source.oteryn_authored",
                    "source_revision": "fixture-r1",
                    "target": record["source_bindings"][0]["target"],
                }
                path.write_text(validate.canonical(shard), encoding="utf-8")
                try:
                    errors = validate.validate(self.root)
                finally:
                    path.write_bytes(original)
                self.assertTrue(
                    any(
                        ": schema:" in error and "authored_teleport_binding" in error
                        for error in errors
                    ),
                    errors,
                )

    def test_rejects_binding_that_targets_another_record(self):
        shard = self.shard("Transition.Teleport")
        shard["records"][0]["source_bindings"][0]["target"]["key"] = (
            "oteryn:transition.teleport.x1_y1_z7"
        )
        self.rewrite("Transition.Teleport", shard)
        self.assertTrue(
            any("binding target" in e for e in validate.validate(self.root))
        )


def wiki_page(pageid: int, title: str, wikitext: str, revid: int | None = None) -> dict:
    return {
        "pageid": pageid,
        "revisions": [
            {
                "revid": revid or pageid * 10,
                "slots": {"main": {"content": wikitext}},
                "timestamp": "2026-01-01T00:00:00Z",
            }
        ],
        "title": title,
    }


CAVE_TEXT = """{{Infobox Hunt
| name            = Test Cave <!-- ignored -->
| city            = [[Test Town]]
| location        = West of Test Town, {{Mapper Coords|3.232|3.233|7|3|text=here}}.
| lvlknights      = 50
| lvlpaladins     = ?
| lvlmages        = 600?
| skknights       = 70
}}
Prose that must never be stored.
{{Infobox Hunt Skills
| areaname = Deep
}}
== Creatures ==
{{CreatureList|type=List/Sorted|caption=Creatures
 |Rat
 |Cave_Rat <!-- appears while digging -->
 |Rat
}}
{{CreatureList|caption=Deep
 |Bat
}}
"""
PAGES = [
    wiki_page(11, "Test Cave", CAVE_TEXT),
    wiki_page(
        12,
        "Nowhere Hole",
        "{{Infobox Hunt\n| city = [[Unknown Land]]\n| location = Somewhere.\n"
        "| lvlknights = 8\n}}\n",
    ),
    wiki_page(
        13,
        "Double Trouble",
        "{{Infobox Hunt\n| city = test town\n"
        "| location = {{Mapper Coords|3.232|3.233|7|3|text=here}} or "
        "{{Mapper Coords|text=there|3.240|3.233|7|3}}\n| lvlmages = 20\n}}\n",
    ),
    wiki_page(
        14,
        "Far Away",
        "{{Infobox Hunt\n| city = Test Town\n"
        "| location = {{Mapper Coords|30.0|3.233|7|3}}\n}}\n",
    ),
    wiki_page(15, "Overview", "Just a list page."),
    wiki_page(16, "Skills Only", "{{Infobox Hunt Skills\n| areaname = X\n}}"),
]


class SnapshotParseTest(unittest.TestCase):
    def test_raw_facts_of_a_synthetic_infobox(self):
        facts = snapshot_tool.raw_facts(CAVE_TEXT)
        self.assertEqual(
            facts,
            {
                "city": "[[Test Town]]",
                "creatures": ["Rat", "Cave_Rat", "Rat", "Bat"],
                "location_coordinates": ["3.232|3.233|7|3|text=here"],
                "lvlknights": "50",
                "lvlmages": "600?",
                "lvlpaladins": "?",
            },
        )

    def test_snapshot_stores_hashes_and_facts_never_prose(self):
        snapshot = snapshot_tool.build_snapshot(PAGES, "2026-09-29")
        self.assertEqual(
            [row["title"] for row in snapshot["pages"]],
            ["Test Cave", "Nowhere Hole", "Double Trouble", "Far Away"],
        )
        self.assertEqual(
            [row["title"] for row in snapshot["pages_without_hunt_infobox"]],
            ["Overview", "Skills Only"],
        )
        self.assertNotIn("Prose that must never", json.dumps(snapshot))
        self.assertEqual(
            snapshot["pages"][0]["sha256"],
            snapshot_tool.hashlib.sha256(CAVE_TEXT.encode()).hexdigest(),
        )
        self.assertEqual(
            (snapshot["pages"][0]["pageid"], snapshot["pages"][0]["revid"]), (11, 110)
        )

    def test_no_infobox_and_unbalanced_templates_yield_no_facts(self):
        self.assertIsNone(snapshot_tool.raw_facts("plain page"))
        self.assertIsNone(snapshot_tool.raw_facts("{{Infobox Hunt\n| city = X"))

    def test_second_coordinate_form_keeps_named_parameter_first(self):
        text = (
            "{{Infobox Hunt\n| location = {{Mapper Coords|text=here|3.1|3.2|7|3}}\n}}"
        )
        self.assertEqual(
            snapshot_tool.raw_facts(text)["location_coordinates"],
            ["text=here|3.1|3.2|7|3"],
        )


class HuntingParseTest(unittest.TestCase):
    def test_mapper_coords_convert_to_absolute_tiles(self):
        # Thais temple 32369,32241,7 in the same frame as the City Areas.
        self.assertEqual(
            hunting.parse_mapper_coords("126.113|125.241|7|3|text=here"),
            (32369, 32241, 7),
        )
        self.assertEqual(
            hunting.parse_mapper_coords("text=here|126.113|125.241|7|3|3"),
            (32369, 32241, 7),
        )

    def test_mapper_coords_reject_anything_not_exactly_that_form(self):
        for raw in (
            "126.113|125.241",
            "126.256|125.241|7",
            "126|125.241|7",
            "126.113|125.241|16",
            "126.113|125.241|x",
            "text=here",
            "",
        ):
            self.assertIsNone(hunting.parse_mapper_coords(raw), raw)

    def test_levels_are_plain_integers_only(self):
        self.assertEqual(hunting.parse_level(" 350 "), 350)
        for raw in (None, "", "?", "600?", "20-30", "0", "99999"):
            self.assertIsNone(hunting.parse_level(raw), raw)


class HuntingPlaceEndToEndTest(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        patch = mock.patch.object(validate, "SCRIPT_TELEPORTS", ())
        patch.start()
        self.addCleanup(patch.stop)
        blobs = {
            "data-global/world/world.otbm": fixture_map(),
        }
        add_areas(self.root)
        self.write(convert.build(blobs, self.root, scripts=()))
        self.load(snapshot_tool.build_snapshot(PAGES, "2026-09-29"))

    def tearDown(self):
        shutil.rmtree(self.root)

    def write(self, files: dict[str, bytes]):
        for path, data in files.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_bytes(data)

    def load(self, snapshot: dict):
        data = snapshot_tool.canonical(snapshot)
        self.write({hunting.SNAPSHOT: data})
        self.out = hunting.build(data, self.root)
        self.write(self.out)

    def shard_path(self):
        return (
            self.root
            / "content/world/areas/hunting-places/hunting-places-00000-00003.json"
        )

    def records(self):
        return {
            r["declaration"]["name"]: r
            for r in json.loads(self.shard_path().read_text())["records"]
        }

    def test_fixture_converts_to_valid_records(self):
        self.assertEqual(validate.validate(self.root), [])
        records = self.records()
        cave = records["Test Cave"]["declaration"]
        self.assertEqual(cave["identity"]["key"], "oteryn:area.hunting_place.test_cave")
        self.assertEqual(cave["city"]["key"], "oteryn:content.area.city.test_town")
        self.assertEqual(
            cave["position"],
            {
                "coordinate_frame": convert.COORDINATE_FRAME,
                "floor": 7,
                "x": 1000,
                "y": 1001,
            },
        )
        self.assertEqual(cave["recommended_levels"], {"knight": 50})
        self.assertEqual(
            cave["source_facts"],
            {"city_name": "Test Town", "creature_names": ["Bat", "Cave Rat", "Rat"]},
        )
        binding = records["Test Cave"]["source_bindings"][0]
        self.assertEqual(
            (
                binding["identity_namespace"],
                binding["external_id"],
                binding["source_revision"],
            ),
            ("tibiawiki-fandom/page-id", "11", "110"),
        )

    def test_unparsable_facts_are_omitted_and_counted(self):
        records = self.records()
        nowhere = records["Nowhere Hole"]["declaration"]
        self.assertNotIn("city", nowhere)
        self.assertEqual(nowhere["source_facts"], {"city_name": "Unknown Land"})
        self.assertNotIn("position", nowhere)
        self.assertNotIn("position", records["Double Trouble"]["declaration"])
        self.assertEqual(
            records["Double Trouble"]["declaration"]["city"]["key"],
            "oteryn:content.area.city.test_town",
        )
        self.assertNotIn("position", records["Far Away"]["declaration"])
        summary = json.loads(self.out[hunting.SUMMARY])
        self.assertEqual(summary["families"], {"Area.HuntingPlace": 4})
        self.assertEqual(
            summary["records_with"],
            {"city": 3, "creatures": 1, "levels": 3, "position": 1},
        )
        self.assertEqual(
            summary["not_imported"],
            {
                "city_absent": 0,
                "city_unmatched": 1,
                "creature_names_unparsed": 0,
                "levels_absent": 1,
                "pages_without_hunt_infobox": 2,
                "position_absent": 1,
                "position_ambiguous": 1,
                "position_unparsed": 1,
            },
        )

    def test_conversion_is_deterministic(self):
        self.assertEqual(
            hunting.build(
                snapshot_tool.canonical(
                    json.loads((self.root / hunting.SNAPSHOT).read_text())
                ),
                self.root,
            ),
            self.out,
        )

    def test_renamed_page_keeps_its_key_and_new_page_gets_a_slug(self):
        pages = [
            wiki_page(11, "Renamed Cave", CAVE_TEXT, 111),
            wiki_page(
                21, "Fresh Hole", PAGES[1]["revisions"][0]["slots"]["main"]["content"]
            ),
        ]
        self.load(snapshot_tool.build_snapshot(pages, "2026-10-01"))
        keys = {
            r["declaration"]["name"]: r["declaration"]["identity"]["key"]
            for r in json.loads(
                (
                    self.root
                    / "content/world/areas/hunting-places/hunting-places-00000-00001.json"
                ).read_text()
            )["records"]
        }
        self.assertEqual(
            keys,
            {
                "Renamed Cave": "oteryn:area.hunting_place.test_cave",
                "Fresh Hole": "oteryn:area.hunting_place.fresh_hole",
            },
        )

    def test_new_page_colliding_with_a_committed_key_fails_closed(self):
        pages = [*PAGES[:1], wiki_page(31, "Test Cave", CAVE_TEXT)]
        with self.assertRaises(convert.ConvertError):
            snapshot = snapshot_tool.canonical(
                snapshot_tool.build_snapshot(pages, "2026-10-01")
            )
            hunting.build(snapshot, self.root)

    def test_rejects_snapshot_with_repeated_or_foreign_shape(self):
        pages = [PAGES[0], wiki_page(11, "Twin", CAVE_TEXT)]
        with self.assertRaises(convert.ConvertError):
            hunting.build(
                snapshot_tool.canonical(
                    snapshot_tool.build_snapshot(pages, "2026-10-01")
                ),
                self.root,
            )
        with self.assertRaises(convert.ConvertError):
            hunting.build(b'{"schema":"other","pages":[]}\n', self.root)

    def rewrite(self, mutate):
        shard = json.loads(self.shard_path().read_text())
        mutate(shard)
        self.shard_path().write_text(validate.canonical(shard), encoding="utf-8")

    def errors(self):
        return validate.validate(self.root)

    def test_rejects_unknown_city_reference(self):
        def mutate(shard):
            for record in shard["records"]:
                if "city" in record["declaration"]:
                    record["declaration"]["city"]["key"] = (
                        "oteryn:content.area.city.nowhere"
                    )

        self.rewrite(mutate)
        self.assertTrue(any("is not an AREAS-1 City Area" in e for e in self.errors()))

    def test_rejects_position_outside_the_map_extent(self):
        def mutate(shard):
            shard["records"][0]["declaration"]["position"] = {
                "coordinate_frame": convert.COORDINATE_FRAME,
                "floor": 7,
                "x": 5000,
                "y": 5,
            }

        self.rewrite(mutate)
        self.assertTrue(
            any("outside the source map extent" in e for e in self.errors())
        )

    def test_rejects_unsorted_keys(self):
        self.rewrite(lambda shard: shard["records"].reverse())
        self.assertTrue(any("unique and sorted" in e for e in self.errors()))

    def test_rejects_page_revision_outside_the_pinned_snapshot(self):
        def mutate(shard):
            shard["records"][0]["source_bindings"][0]["source_revision"] = "999"

        self.rewrite(mutate)
        self.assertTrue(any("not in the pinned snapshot" in e for e in self.errors()))

    def test_rejects_counts_that_differ_from_the_records(self):
        def mutate(shard):
            for record in shard["records"]:
                record["declaration"].pop("position", None)

        self.rewrite(mutate)
        self.assertTrue(any("capture counts differ" in e for e in self.errors()))

    def test_check_reports_and_write_removes_extra_hunting_shards(self):
        extra = (
            self.root
            / "content/world/areas/hunting-places/hunting-places-00500-00999.json"
        )
        extra.write_text("{}\n")
        self.assertEqual(
            hunting.base.generated_extras(self.out, self.root),
            ["content/world/areas/hunting-places/hunting-places-00500-00999.json"],
        )
        self.assertEqual(hunting.base.apply(self.out, True, self.root), 1)
        self.assertEqual(hunting.base.apply(self.out, False, self.root), 0)
        self.assertFalse(extra.exists())

    def test_rejects_edited_snapshot_stray_file_and_non_canonical_bytes(self):
        path = self.root / hunting.SNAPSHOT
        path.write_text(path.read_text().replace("Test Cave", "Test Cove"))
        (self.root / "content/world/areas/hunting-places/extra.json").write_text("{}\n")
        index = self.root / "content/world/areas/hunting-places/index.json"
        index.write_text(index.read_text() + " ")
        errors = self.errors()
        self.assertTrue(any("differs from the sha256 pinned" in e for e in errors))
        self.assertTrue(any("files other than" in e for e in errors))
        self.assertTrue(any("not canonical" in e for e in errors))

    def test_rejects_schema_violation_in_a_record(self):
        def mutate(shard):
            shard["records"][0]["declaration"]["recommended_levels"] = {"knight": 0}

        self.rewrite(mutate)
        self.assertTrue(any("schema" in e for e in self.errors()))


class QuarryProducerTest(unittest.TestCase):
    def test_metadata_rejects_moved_quarry_portal(self):
        source = (quarry.ROOT / quarry.DESCRIPTOR).read_bytes()
        extent = {"width": 65536, "height": 65536}
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            descriptor = root / quarry.DESCRIPTOR
            descriptor.parent.mkdir(parents=True)
            for edge in ("from", "to"):
                with self.subTest(edge=edge):
                    variant = json.loads(source)
                    variant["portals"][0][edge][0] += 1
                    descriptor.write_bytes(quarry.canonical(variant))
                    with self.assertRaisesRegex(convert.ConvertError, "return portal"):
                        convert.authored_portal_sources(root, extent)

    def test_publication_recovers_after_each_partial_replacement(self):
        replace = quarry.replace_bytes
        initial = {path: b"previous" for path in quarry.OUTPUTS}
        source_inputs = dict.fromkeys(quarry.RECOVERY_INPUTS, b"source")
        generated = {path: path.encode() for path in quarry.OUTPUTS}
        for interrupted in quarry.OUTPUTS[:-1]:
            with (
                self.subTest(interrupted=interrupted),
                tempfile.TemporaryDirectory() as work,
            ):
                root = Path(work)
                for path, data in {**initial, **source_inputs}.items():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(data)

                def stop_after_replace(path, data, stage, stop_path=root / interrupted):
                    replace(path, data, stage)
                    if path == stop_path:
                        raise OSError("publication interrupted")

                with (
                    mock.patch.object(
                        quarry, "overlay_outputs", lambda out, _: out.update(generated)
                    ),
                    mock.patch.object(quarry, "replace_bytes", stop_after_replace),
                    self.assertRaisesRegex(OSError, "publication interrupted"),
                ):
                    quarry.publish(root, check=False, recover_only=False)

                with self.assertRaisesRegex(ValueError, "publication is pending"):
                    quarry.publish(root, check=True, recover_only=False)
                quarry.publish(root, check=False, recover_only=True)
                actual = {path: (root / path).read_bytes() for path in generated}
                self.assertEqual(actual, generated)
                self.assertFalse((root / quarry.RECOVERY).exists())

    def test_interrupted_staging_leaves_no_unindexed_files(self):
        interrupt = """
import os
from pathlib import Path
import signal
import sys

import drift_watch_quarry as quarry

root, interrupted = Path(sys.argv[1]), Path(sys.argv[2])
replace = os.replace

def stop_before_replace(src, dst):
    if dst == interrupted:
        os.kill(os.getpid(), signal.SIGKILL)
    replace(src, dst)

os.replace = stop_before_replace
quarry.overlay_outputs = lambda out, _: out.update(
    {path: path.encode() for path in quarry.OUTPUTS}
)
quarry.publish(root, check=False, recover_only=False)
"""
        initial = dict.fromkeys(quarry.OUTPUTS, b"previous")
        generated = {path: path.encode() for path in quarry.OUTPUTS}
        inputs = dict.fromkeys(quarry.RECOVERY_INPUTS, b"source")
        for interrupted in (quarry.RECOVERY, *quarry.OUTPUTS):
            with (
                self.subTest(interrupted=interrupted),
                tempfile.TemporaryDirectory() as work,
            ):
                root = Path(work)
                for path, data in {**initial, **inputs}.items():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(data)
                child = subprocess.run(
                    [
                        sys.executable,
                        "-c",
                        interrupt,
                        str(root),
                        str(root / interrupted),
                    ],
                    cwd=Path(quarry.__file__).parent,
                    capture_output=True,
                    check=False,
                    text=True,
                )
                self.assertEqual(child.returncode, -signal.SIGKILL, child.stderr)
                quarry.publish(root, check=False, recover_only=True)
                if interrupted == quarry.RECOVERY:
                    self.assertEqual(
                        list((root / quarry.RECOVERY).parent.iterdir()), []
                    )
                    self.assertEqual(
                        {path: (root / path).read_bytes() for path in initial}, initial
                    )
                    with mock.patch.object(
                        quarry, "overlay_outputs", lambda out, _: out.update(generated)
                    ):
                        quarry.publish(root, check=False, recover_only=False)
                actual = {
                    path.relative_to(root).as_posix(): path.read_bytes()
                    for path in root.rglob("*")
                    if path.is_file()
                }
                self.assertEqual(actual, {**generated, **inputs})


class CommittedContentTest(unittest.TestCase):
    def test_committed_families_validate(self):
        self.assertEqual(validate.validate(convert.ROOT), [])


if __name__ == "__main__":
    unittest.main()
