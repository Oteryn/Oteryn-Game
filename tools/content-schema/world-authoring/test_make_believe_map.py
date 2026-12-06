"""Verify Make Believe room landmarks in the published Oteryn placement regions."""

import json
import unittest
from pathlib import Path

import world_region_codec as codec

PLACEMENTS = Path(__file__).resolve().parents[3] / "content/world/placements"


class MakeBelieveMapTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        index = json.loads((PLACEMENTS / "index.json").read_bytes())
        cls.palette = [entry["source_item_id"] for entry in index["palette"]]
        cls.regions = {}

    def items_at(self, x, y, z):
        region = codec.region_name(z, x // codec.REGION_SIZE, y // codec.REGION_SIZE)
        if region not in self.regions:
            _, _, _, sectors = codec.decode_region((PLACEMENTS / region).read_bytes())
            self.regions[region] = {
                (tx, ty): {
                    self.palette[k]: attrs or {}
                    for k, depth, attrs in items
                    if depth == 0
                }
                for _, tiles in sectors
                for tx, ty, _, _, _, items in tiles
            }
        return self.regions[region][x, y]

    def test_portal_routes_and_levers(self):
        for source, item, destination in (
            ((33973, 32635, 1), 37000, (33681, 32685, 15)),
            ((33973, 32636, 1), 37000, (33681, 32685, 15)),
            ((33679, 32684, 15), 37000, (33975, 32636, 1)),
            ((33998, 32620, 8), 37000, (33990, 32617, 1)),
            ((33998, 32633, 8), 34111, (33990, 32623, 1)),
            ((34000, 32658, 8), 34111, (33990, 32623, 1)),
        ):
            with self.subTest(source=source):
                self.assertEqual(self.items_at(*source)[item]["teleport"], destination)
        for lever in ((34000, 32649, 8), (33679, 32686, 15), (33679, 32749, 15)):
            with self.subTest(lever=lever):
                self.assertIn(8911, self.items_at(*lever))

    def test_maior_domus_staging_strip_and_plate_footprints(self):
        for y in range(32687, 32692):
            with self.subTest(staging_tile=(33679, y, 15)):
                self.assertIn(18013, self.items_at(33679, y, 15))

        for x, y in ((33735, 32690), (33751, 32690), (33743, 32696)):
            for offset in (-1, 0, 1):
                for tile_x, tile_y, item in (
                    (x + offset, y - 2, 32984),
                    (x + offset, y + 2, 32985),
                    (x - 2, y + offset, 32986),
                    (x + 2, y + offset, 32987),
                ):
                    with self.subTest(plate_border=(tile_x, tile_y, 15), item=item):
                        self.assertIn(item, self.items_at(tile_x, tile_y, 15))

    def test_ornamented_floors_and_vocation_pedestals(self):
        for x in (33995, 34001):
            for y in (32623, 32627, 32631):
                with self.subTest(floor=(x, y, 8)):
                    self.assertIn(51636, self.items_at(x, y, 8))
        for x, y, item in (
            (33732, 32748, 54393),  # druid
            (33732, 32756, 54394),  # monk
            (33742, 32759, 54391),  # paladin
            (33752, 32748, 54392),  # sorcerer
            (33752, 32756, 54390),  # knight
        ):
            for dx, dy in ((0, 0), (1, 0), (0, 1), (1, 1)):
                with self.subTest(pedestal=(x + dx, y + dy, item)):
                    self.assertIn(item, self.items_at(x + dx, y + dy, 15))


if __name__ == "__main__":
    unittest.main()
