"""Bounded smoke checks for the unpublished Quarry Cistern overlay."""

import unittest
from copy import deepcopy

import quarry_cistern as cistern


class PlacementFixture:
    """Minimal pre-projection regions using only the installed palette."""

    def __init__(self, document):
        qpath, cpath, _, _ = cistern.placement_paths(document)
        palette = cistern.read_json(cistern.ROOT / cistern.INDEX)["palette"]
        (ground,) = (i for i, row in enumerate(palette) if row["source_item_id"] == 351)
        self.raw = {}
        regions = []
        floors = (document["quarry"]["z"], document["origin"][2])
        for path, floor in zip((qpath, cpath), floors, strict=True):
            x, y = 32540, 31025
            raw = cistern.encode_overlay(
                (floor, x // 256, y // 256),
                {(x, y, floor): (x, y, 0, 0, (), [(ground, 0, None)])},
            )
            self.raw[path] = raw
            regions.append(
                {"path": path, "sha256": cistern.digest(raw), "tiles": 1, "items": 1}
            )
        totals = {"items": 2, "tiles": 2, "sectors": 2, "regions": 2}
        self.placements = {
            "palette": palette,
            "regions": regions,
            "shards": [qpath, cpath],
            "source": {},
            "totals": totals,
        }
        capture = {
            "source": {},
            "totals": totals,
            "bytes_on_disk": sum(map(len, self.raw.values())),
            "tiles_by_floor": {str(floor): 1 for floor in floors},
            "tiles_with_house": 0,
            "tiles_with_zone": 0,
            "item_attributes": {"teleport": 0},
            "palette": {
                "families": {"item": {"occurrences": 2}},
                "provisional": {"occurrences": 0},
            },
        }
        self.raw[cistern.INDEX] = cistern.metadata.canonical(self.placements)
        self.raw[cistern.CAPTURE] = cistern.metadata.canonical(capture)

    def region(self, placements, address):
        path = cistern.PLACEMENTS / cistern.codec.region_name(*address)
        (record,) = (
            row for row in placements["regions"] if row["path"] == path.as_posix()
        )
        raw = self.raw[path.as_posix()]
        actual, tiles = cistern.cells(raw)
        if (
            actual != address
            or len(tiles) != record["tiles"]
            or cistern.digest(raw) != record["sha256"]
        ):
            raise ValueError(
                f"Placement fixture does not match the placement index: {path}"
            )
        return path, raw, tiles


class QuarryCisternSmoke(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.document = cistern.read_json(cistern.DESCRIPTOR)
        cls.staging = PlacementFixture(cls.document)
        cls.result = cistern.build(
            cls.document,
            placements=cls.staging.placements,
            read_region=cls.staging.region,
        )

    def test_fixture_cells_survive_b3_round_trip(self):
        cistern_path, _ = self.result["staging_paths"]
        self.assertEqual(self.result["base"], self.staging.raw[cistern_path.as_posix()])
        base = cistern.cells(self.result["base"])[1]
        merged = cistern.cells(self.result["merged"])[1]
        authored = self.result["authored"]
        self.assertFalse(base.keys() & authored.keys())
        self.assertEqual(merged, base | authored)

    def test_rebuild_is_deterministic(self):
        self.assertEqual(
            cistern.build(
                self.document,
                placements=self.staging.placements,
                read_region=self.staging.region,
            ),
            self.result,
        )

    def test_rejects_staging_and_candidate_overlap(self):
        occupied, tile = next(iter(self.result["authored"].items()))
        read_region = self.staging.region

        def region_with_collision(placements, address):
            path, raw, retained = read_region(placements, address)
            if address[0] == occupied[2]:
                retained[occupied] = tile
            return path, raw, retained

        with self.assertRaisesRegex(ValueError, "overlap"):
            cistern.build(
                self.document,
                placements=self.staging.placements,
                read_region=region_with_collision,
            )

        reserved = deepcopy(self.document)
        reserved["quarry"]["reserved"]["collision"] = list(occupied)
        with self.assertRaisesRegex(ValueError, "overlap"):
            cistern.build(
                reserved, placements=self.staging.placements, read_region=read_region
            )

    def test_rejects_split_pads_and_broken_routes(self):
        walkable = self.result["walkable"]
        pads = self.result["pads"]
        routes = self.result["routes"]
        stations = self.result["stations"]
        with self.assertRaisesRegex(ValueError, "separated"):
            cistern.validate_routes(walkable, (pads[0], pads[0]), routes, stations)
        with self.assertRaisesRegex(ValueError, "connectivity|loop"):
            cistern.validate_routes(
                walkable - {routes["full"][1]}, pads, routes, stations
            )

    def test_rejects_provisional_stock_palette_entry(self):
        entry = self.result["stock"]["water"]["palette"].copy()
        entry["provisional"] = True
        with self.assertRaisesRegex(ValueError, "stock Terrain"):
            cistern.validate_stock(
                entry, self.result["stock"]["water"]["terrain"], False
            )

    def test_pads_are_inert_and_quarry_sockets_are_vacant(self):
        authored = self.result["authored"]
        pad_index = self.result["stock"]["pad"]["index"]
        for pad in self.result["pads"]:
            self.assertEqual(
                authored[pad], (*pad[:2], 0, 0, (), [(pad_index, 0, None)])
            )
        quarry = self.document["quarry"]
        self.assertEqual(
            self.result["sockets"],
            {(x, y, quarry["z"]) for x, y, _ in self.result["pads"]},
        )


if __name__ == "__main__":
    unittest.main()
