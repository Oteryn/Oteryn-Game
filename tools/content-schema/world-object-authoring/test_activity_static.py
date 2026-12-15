"""Source scene decoration never manufactures inventory Item identity."""

import copy
import json
import sys
import unittest
from pathlib import Path

import activity_static
import classic_quest_ground
import cook_static
import world_objects

ROOT = Path(__file__).resolve().parents[3]


class ActivityStaticTests(unittest.TestCase):
    def test_bear_cave_note_has_one_position_across_publishers(self):
        index = json.loads((ROOT / classic_quest_ground.INDEX).read_bytes())
        expected = index["notes"]
        bear = classic_quest_ground.NOTE
        first = expected.replace(bear, "")
        marker = " Additionally two appearance-only Blood Vestibule"
        index["notes"] = first.replace(marker, bear + marker)
        self.assertEqual(
            activity_static.compose_terrain_notes(index["notes"]), expected
        )
        published = classic_quest_ground.outputs(terrain_index=json.dumps(index))
        self.assertEqual(
            json.loads(published[classic_quest_ground.INDEX])["notes"], expected
        )

    def test_m25_exact_source_static_cohort_is_registered_without_item_aliases(self):
        # Actual pinned OTBM room+waiting+exit stacks; each source.policies row
        # is immutable, nonpickupable and has no dynamic Item owner.
        expected = frozenset(
            [
                34628,
                40242,
                40251,
                40252,
                40282,
                40309,
                40310,
                40311,
                40312,
                40313,
                40314,
                40315,
                40316,
                40317,
                40318,
                40319,
                40320,
                40321,
                40322,
                40323,
                40329,
                40332,
                40333,
                40334,
                40337,
                40338,
                40339,
                40340,
                40341,
                40342,
                40343,
                40344,
                40345,
                40346,
                40347,
                40348,
                40351,
                40352,
                40353,
                40360,
                40361,
                40387,
                40388,
                40391,
                40393,
                40397,
                40400,
                40405,
                40406,
                40414,
                40437,
                40439,
                40449,
                40454,
                40456,
                40471,
                40472,
                40473,
                40474,
                40477,
                40478,
                40479,
                40480,
                40492,
                44481,
                44482,
                44483,
                44485,
                44489,
                44491,
                44493,
                44494,
                44498,
                44499,
                44500,
                44502,
            ]
        )
        self.assertTrue(expected <= activity_static.IDENTIFIERS)
        self.assertEqual(activity_static.M25_IDENTIFIERS, expected)
        self.assertEqual(len(expected), 76)

    def test_all_capture_static_ids_have_non_item_publication(self):
        keys = {
            row[0]
            for row in json.loads(
                (
                    ROOT / "tools/content-schema/native-gameplay/item-keys.json"
                ).read_bytes()
            )["records"]
        }
        missing = set()
        for path in (ROOT / "content/encounters").glob("*/source-room.json"):
            for binding in json.loads(path.read_bytes())["source_identity_bindings"]:
                identifier = int(binding["external_id"])
                if f"oteryn:item.tibia.i{identifier}" not in keys:
                    missing.add(identifier)
        # Restore-only source ground need not be present in the initial tile stack.
        anomaly = json.loads(
            (ROOT / "content/encounters/callback-anomaly/source-room.json").read_bytes()
        )
        self.assertTrue(
            any(p["server_item_id"] == 23049 for p in anomaly["item_policies"])
        )
        missing.add(23049)
        registry = json.loads(
            (ROOT / "content/world/source-static-definitions.json").read_bytes()
        )
        missing.add(33276)
        self.assertEqual(len(missing), 238)
        public_traversal = {50564, 51875, 51877, 53441, 54578, 54581}
        self.assertTrue(missing.isdisjoint(public_traversal))
        self.assertEqual(
            {row["source_item_id"] for row in registry["records"]},
            missing | public_traversal | set(cook_static.IDS),
        )
        for row in registry["records"]:
            self.assertIn(row["identity"]["family"], ["Terrain", "WorldObject"])
            self.assertFalse(row["policy"]["pickupable"])
            self.assertFalse(row["policy"]["movable"])
            self.assertIsNone(row["policy"]["dynamic_kind"])

    def test_marapur_research_scenery_keeps_qualified_appearances_and_no_item_aliases(
        self,
    ):
        import shards_static

        rows = list(shards_static.records(*activity_static.official_appearances()))
        self.assertEqual([row["source_item_id"] for row in rows], [53532, 53542])
        for row in rows:
            source = row["catalogue_record"]
            self.assertEqual(source["identity"]["family"], "WorldObject")
            self.assertNotIn("item_pointer", source["provenance"])
            self.assertEqual(world_objects.validate_record(source), [])
            altered = copy.deepcopy(source)
            altered["provenance"]["source_item_id"] = 2471
            self.assertTrue(world_objects.validate_record(altered))

    def test_draccoon_scenery_accepts_only_its_qualified_non_item_appearances(self):
        actual = json.loads((ROOT / activity_static.COOK_SHARD).read_bytes())["records"]
        self.assertEqual(
            [row["provenance"]["source_item_id"] for row in actual],
            list(cook_static.IDS),
        )
        for row in actual:
            self.assertEqual(world_objects.validate_record(row), [])
        dust = copy.deepcopy(actual[-1])
        dust["provenance"]["item_pointer"] = {
            "family": "Item",
            "key": "oteryn:item.tibia.i44598",
            "revision": "definition-r1",
        }
        self.assertTrue(world_objects.validate_record(dust))

    def test_ebb_source_decoration_keeps_one_exact_canonical_object_body(self):
        registry = json.loads(
            (ROOT / "content/world/source-static-definitions.json").read_bytes()
        )
        row = next(
            (r for r in registry["records"] if r["source_item_id"] == 33276), None
        )
        self.assertIsNotNone(
            row, "actual three Ebb maps require pinned static33276 facts"
        )
        self.assertEqual(row["identity"]["family"], "WorldObject")
        self.assertFalse(row["policy"]["block_solid"])
        self.assertFalse(row["policy"]["movable"])
        self.assertFalse(row["policy"]["pickupable"])
        self.assertNotIn("item_pointer", row["catalogue_record"]["provenance"])
        actual = [
            r
            for p in (ROOT / "content/world/objects").glob("objects-*.json")
            for r in json.loads(p.read_bytes()).get("records", [])
            if r["identity"]["key"] == row["identity"]["key"]
        ]
        self.assertEqual(
            actual,
            [row["catalogue_record"]],
            "publish exactly one canonical source body, never a duplicate",
        )

    def test_anomaly_restore_has_one_exact_canonical_terrain_body(self):
        registry = json.loads(
            (ROOT / "content/world/source-static-definitions.json").read_bytes()
        )
        expected = next(
            r["catalogue_record"]
            for r in registry["records"]
            if r["source_item_id"] == 23049
        )
        actual = [
            r
            for p in (ROOT / "content/world/terrain").glob("terrain-*.json")
            for r in json.loads(p.read_bytes()).get("records", [])
            if r["identity"]["key"] == expected["identity"]["key"]
        ]
        self.assertEqual(
            actual,
            [expected],
            "source registry must have one canonical exact body, not an appended duplicate",
        )

    def test_anomaly_restore_ground_is_sealed_source_surface(self):
        registry = json.loads(
            (ROOT / "content/world/source-static-definitions.json").read_bytes()
        )
        record = next(
            (r for r in registry["records"] if r["source_item_id"] == 23049), None
        )
        self.assertIsNotNone(
            record,
            "actual Anomaly restore target must have pinned source terrain facts",
        )
        self.assertEqual(record["identity"]["family"], "Terrain")
        pointer = {
            "family": "Item",
            "key": "oteryn:item.tibia.i23049",
            "revision": "definition-r1",
        }
        self.assertEqual(
            record["catalogue_record"]["provenance"]["item_pointer"], pointer
        )
        self.assertEqual(activity_static.preserved_restore_item_pointer(), pointer)
        self.assertEqual(record["policy"]["ground_speed"], 150)
        self.assertFalse(record["policy"]["block_projectile"])
        self.assertEqual(
            record["catalogue_record"]["kind"], world_objects.known("ground")
        )
        self.assertEqual(
            record["catalogue_record"]["walkable"], world_objects.known(True)
        )
        for row in registry["records"]:
            if row["source_item_id"] != 23049:
                self.assertNotIn("item_pointer", row["catalogue_record"]["provenance"])
        for replacement in [None, pointer | {"key": "oteryn:item.tibia.i23054"}]:
            changed = copy.deepcopy(record["catalogue_record"])
            if replacement is None:
                del changed["provenance"]["item_pointer"]
            else:
                changed["provenance"]["item_pointer"] = replacement
            self.assertTrue(world_objects.validate_record(changed))

        # The genuine public breach start retains its source stack and Item
        # palette identity, whose ground facts require this exact Terrain route.
        sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
        import world_region_codec

        z, rx, ry, sectors = world_region_codec.decode_region(
            (ROOT / "content/world/placements/region-z13-x125-y122.b3").read_bytes()
        )
        self.assertEqual((z, rx, ry), (13, 125, 122))
        tiles = [
            tile for _, rows in sectors for tile in rows if tile[:2] == (32119, 31355)
        ]
        self.assertEqual(len(tiles), 1)
        palette = json.loads(
            (ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        self.assertEqual(
            [
                (palette[index], depth, attributes)
                for index, depth, attributes in tiles[0][5]
            ],
            [
                (
                    {
                        "key": pointer["key"],
                        "provisional": False,
                        "source_item_id": 23049,
                    },
                    0,
                    None,
                )
            ],
        )

    def test_vemiath_teleport_destination_is_actual_static_source_tile(self):
        capture = json.loads(
            (
                ROOT / "content/encounters/rotten-blood-vemiath/source-room.json"
            ).read_bytes()
        )
        target = next(
            (
                tile
                for tile in capture["tiles"]
                if tile["source_position"] == [34001, 31820, 15]
            ),
            None,
        )
        self.assertIsNotNone(
            target, "source34111 Teleport arrival must be a genuine captured OTBM tile"
        )
        self.assertEqual(
            [item["server_item_id"] for item in target["items"]], [36344, 42671]
        )
        registry = json.loads(
            (ROOT / "content/world/source-static-definitions.json").read_bytes()
        )
        record = next(
            row for row in registry["records"] if row["source_item_id"] == 42671
        )
        self.assertEqual(record["identity"]["family"], "WorldObject")
        self.assertNotIn("item_pointer", record["catalogue_record"]["provenance"])
        self.assertFalse(record["policy"]["movable"])
        self.assertFalse(record["policy"]["pickupable"])
        self.assertIsNone(record["policy"]["dynamic_kind"])

    def test_published_source_collision_and_no_item_pointer_are_protected(self):
        rows = json.loads(
            activity_static.outputs()[activity_static.SHARDS["WorldObject"]]
        )["records"]
        actual = next(
            row for row in rows if row["provenance"]["source_item_id"] == 39095
        )
        self.assertEqual(world_objects.validate_record(actual), [])
        changed = copy.deepcopy(actual)
        changed["collision"]["blocks_movement"]["value"] = not changed["collision"][
            "blocks_movement"
        ]["value"]
        self.assertTrue(world_objects.validate_record(changed))
        changed = copy.deepcopy(actual)
        changed["provenance"]["item_pointer"] = {
            "family": "Item",
            "key": "oteryn:item.tibia.i39095",
            "revision": "definition-r1",
        }
        self.assertTrue(
            world_objects.validate_record(changed),
            "appearance geometry cannot mint an Item pointer",
        )


if __name__ == "__main__":
    unittest.main()
