"""The field observation must remain reachable on the shipped, unmodified World."""

import json
import sys
import unittest
from pathlib import Path

from world_region_codec import decode_region

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/npc-authoring"))
from chosen_placement_adjustments import ground_item


class CourtyardSightlineTest(unittest.TestCase):
    def test_native_sundial_and_approach(self):
        world = ROOT / "content/world"
        path = ROOT / "content/quests/world-callbacks/courtyard-sightline.json"
        notice, inspect = json.loads(path.read_bytes())["callbacks"]
        route = [(32708, y) for y in range(31307, 31311)]
        self.assertEqual(
            notice["selector"]["position"], {"x": 32708, "y": 31307, "floor": -7}
        )
        target = inspect["selector"]
        self.assertEqual(target["position"], {"x": 32708, "y": 31310, "floor": -7})
        self.assertEqual(
            target["native"],
            {"position": target["position"], "ordinal": 1, "appearance": 8320},
        )
        self.assertEqual((target["ordinal"], target["appearance"]), (1, 8320))

        palette = json.loads((world / "placements/index.json").read_bytes())["palette"]
        region = world / "placements/region-z07-x127-y122.b3"
        z, _, _, sectors = decode_region(region.read_bytes())
        self.assertEqual(z, 7)
        tiles = {tile[:2]: tile for _, rows in sectors for tile in rows}
        for at in route[:-1]:
            x, y, flags, house, _, stack = tiles[at]
            self.assertEqual((flags, house, len(stack)), (0, 0, 1))
            self.assertTrue(ground_item(ROOT, stack[0][0], (x, y, z)))
        occupied = {
            (cell["x"], cell["y"], cell["floor"])
            for p in (world / "npc-placements").glob("placements-*.json")
            for row in json.loads(p.read_bytes())["records"]
            for cell in [row["declaration"]["cell"]]
        }
        self.assertTrue(occupied.isdisjoint((x, y, z) for x, y in route))
        # The four fixed pieces identify the dial and its northeast corner.
        for at, appearance in [
            ((32707, 31310), 8319),
            ((32708, 31310), 8320),
            ((32707, 31311), 8321),
            ((32708, 31311), 8322),
        ]:
            x, y, _, house, _, stack = tiles[at]
            self.assertEqual((house, len(stack)), (0, 2))
            self.assertTrue(ground_item(ROOT, stack[0][0], (x, y, z)))
            slot, depth, attributes = stack[1]
            self.assertEqual((depth, attributes), (0, None))
            self.assertEqual(palette[slot]["key"], f"oteryn:item.tibia.i{appearance}")
            self.assertFalse(palette[slot]["provisional"])
