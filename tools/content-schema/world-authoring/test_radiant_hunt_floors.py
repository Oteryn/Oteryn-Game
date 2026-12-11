"""Cross-check the native Radiant hunt tiles, spawn cells and hunting-place catalogue.

The cell/species digests come from CrystalServer 201189f871d23597b82caf88fd611454a2ddefb8,
data-global/world/world-monster.xml (Git blob 7949251d25d8db8f0b2ca65b67df76ac577a5caf).
For each regular Radiant use the spawn centre plus the monster's x/y offsets and the
centre's z. Sort (x, y, z, lowercase name) tuples and hash the UTF-8 lines below.
"""

import hashlib
import json
import unittest
from collections import defaultdict
from pathlib import Path

from world_region_codec import decode_region, region_name

WORLD = Path(__file__).resolve().parents[3] / "content/world"
CREATURES = Path(__file__).resolve().parents[3] / "content/creatures/definitions"
FLOORS = {
    2: (
        "Radiant Ascendancy",
        93,
        "69281bafa16e2fcce9f64a512dc8c98393ac5c0a5424886d8f3dd63dce7786c9",
    ),
    3: (
        "Radiant Ascendancy",
        92,
        "0b417c98ae733c261cb5a048d0e5c9142932aaf67fcbf4aa1ab3b2cd5eddcb98",
    ),
    4: (
        "Radiant Skyhold",
        139,
        "d541ca452ba8ffc042561e29c6ca84a848ebcabf3240f055fde5673e807b49b2",
    ),
    5: (
        "Radiant Skyhold",
        74,
        "e37ef1d387d277b33a9fcee7444029066169da8e0981e624b0fa02bc3f280bcb",
    ),
}


class RadiantHuntFloors(unittest.TestCase):
    def test_native_tiles_and_population_match_each_hunting_floor(self):
        names_by_area = {}
        for path in (WORLD / "areas/hunting-places").glob("hunting-places-*.json"):
            for record in json.loads(path.read_bytes())["records"]:
                area = record["declaration"]
                names_by_area[area["name"]] = area["source_facts"].get(
                    "creature_names", []
                )

        defined_creatures = {}
        for path in CREATURES.glob("creatures-*.json"):
            for record in json.loads(path.read_bytes())["records"]:
                defined_creatures[record["definition"]["identity"]["key"]] = record[
                    "authoring"
                ]["profile"]["details"]["display_name"]

        floors = defaultdict(list)
        for path in (WORLD / "spawns").glob("spawns-*.json"):
            for record in json.loads(path.read_bytes())["records"]:
                for point in record["declaration"]["points"]:
                    cell = point["cell"]
                    key = point["creature"]
                    region = (cell["x"] // 256, cell["y"] // 256)
                    if region != (132, 127) or not key.startswith(
                        "oteryn:creature.radiant_"
                    ):
                        continue
                    name = key.removeprefix("oteryn:creature.").replace("_", " ")
                    floors[cell["floor"]].append(
                        (cell["x"], cell["y"], cell["floor"], name)
                    )

        self.assertEqual(set(floors), set(FLOORS))
        for z, (area, count, digest) in FLOORS.items():
            with self.subTest(floor=z, area=area):
                spawns = sorted(floors[z])
                self.assertEqual(len(spawns), count)
                lines = "".join(f"{x},{y},{z}:{name}\n" for x, y, z, name in spawns)
                self.assertEqual(hashlib.sha256(lines.encode()).hexdigest(), digest)
                regular_names = {
                    n.lower() for n in names_by_area[area] if n.startswith("Radiant ")
                }
                self.assertEqual({name for _, _, _, name in spawns}, regular_names)
                devoted_names = {
                    n for n in names_by_area[area] if n.startswith("Devoted Radiant ")
                }
                self.assertEqual(
                    {f"Devoted {name.title()}" for name in regular_names},
                    devoted_names,
                    f"floor {z} regular-to-Devoted catalogue pairing",
                )
                expected_definitions = {
                    f"oteryn:creature.{name.replace(' ', '_')}": name.title()
                    for name in regular_names
                }
                expected_definitions.update(
                    {
                        f"oteryn:creature.devoted_{name.replace(' ', '_')}": (
                            f"Devoted {name.title()}"
                        )
                        for name in regular_names
                    }
                )
                for key, display_name in expected_definitions.items():
                    self.assertEqual(
                        defined_creatures.get(key),
                        display_name,
                        f"floor {z} catalogue creature {key} must match its definition",
                    )

                path = WORLD / "placements" / region_name(z, 132, 127)
                _, _, _, sectors = decode_region(path.read_bytes())
                placed = {
                    (x, y) for _, tiles in sectors for x, y, *_, items in tiles if items
                }
                self.assertEqual({(x, y) for x, y, _, _ in spawns} - placed, set())
