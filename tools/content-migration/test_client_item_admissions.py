"""Exercise the client Item additions without rebuilding any providers."""

import json
import unittest
from pathlib import Path

import client_item_admissions as client
from import_cyclopedia_global import known, load_capture
from market_ware_item_profiles import FRAGMENTS, item_key
from native_profile_composition import MAX_ITEM_PROFILE_BYTES, require_item_record_bound
from register_spell_families import provider_order
from srx1_profile_updates import compact_item_record, encode_updates

ROOT = Path(__file__).resolve().parents[2]


class ClientItems(unittest.TestCase):
    def test_global_references(self):
        capture = load_capture(ROOT)
        rows = []
        client.extend_records(rows, ROOT, capture)
        client.extend_records(rows, ROOT, capture)
        expected = [53009, *range(53174, 53193), 53287, 53288, 53423, 54755]
        self.assertEqual(
            [r["identity"]["key"] for r in rows],
            [f"oteryn:item.tibia.i{i}" for i in expected],
        )
        by_id = dict(zip(expected, rows, strict=True))
        for i, row in by_id.items():
            self.assertFalse(row["materializable"])
            sem = row["semantics"]
            self.assertEqual(
                sem["presentation"]["value"]["name"],
                known(capture[i]["name"].removeprefix("a ").removeprefix("an ")),
            )
            self.assertEqual(sem["stack"]["value"]["stackable"], known(i == 53009))
        self.assertEqual(
            by_id[53192]["semantics"]["container"]["value"]["capacity"], known(24)
        )
        self.assertEqual(
            by_id[53423]["semantics"]["protection"]["value"]["resistances"]["value"][0][
                "percent"
            ],
            known({"numerator": -20, "denominator": 1}),
        )

    @classmethod
    def setUpClass(cls):
        cls.profiles = client.profiles(ROOT)

    def test_profile_bounds_and_existing_plants(self):
        base, starter, updates = [
            json.loads((ROOT / path).read_bytes()) for path in FRAGMENTS
        ]
        client.admit(base, self.profiles, provider_order)
        keys = {item_key(row) for row in base["records"]}
        self.assertEqual(len(keys), len(base["records"]))
        for i in (650, *range(14033, 14039)):
            self.assertIn(f"oteryn:item.tibia.i{i}", keys)
        require_item_record_bound(base, updates, starter)
        added = {item_key(row) for row in self.profiles}
        for row in base["records"]:
            if item_key(row) in added:
                compact_item_record(row)
        self.assertLessEqual(len(encode_updates(base)), MAX_ITEM_PROFILE_BYTES)

    def test_profiles_and_conflicts(self):
        rows = self.profiles

        def order(row):
            return int(row["production_binding"]["external_id"])

        provider = {"records": []}
        client.admit(provider, rows, order)
        client.admit(provider, rows, order)
        self.assertEqual(
            list(map(order, provider["records"])), [908, 8903, 12904, 20182, 21323, 21947]
        )
        shapeshifter, boots, doll, ring, pipe, panther = provider["records"]
        self.assertTrue(boots["admission"]["materializable"])
        self.assertEqual(boots["semantics"]["physical"]["value"]["weight"], known(1000))
        self.assertEqual(boots["semantics"]["equipment"], {"state": "NOT_APPLICABLE"})
        self.assertEqual(doll["semantics"]["physical"]["value"]["weight"], known(1100))
        self.assertEqual(pipe["admission"]["legal_destinations"], ["Ground"])
        self.assertTrue(pipe["attributes"]["immovable_block_solid"])
        self.assertFalse(pipe["admission"]["materializable"])
        for row, slot, level in [
            (shapeshifter, "RING", 0), (ring, "RING", 200), (panther, "EXTRA", 0)
        ]:
            (pattern,) = row["semantics"]["equipment"]["value"]["patterns"]["value"]
            self.assertEqual(pattern["primary_slot"], known(slot))
            self.assertEqual(pattern["level"], known(level))
        self.assertEqual(
            panther["semantics"]["presentation"]["value"]["description"],
            known(load_capture(ROOT)[21947]["basic"]["Description"]),
        )
        with self.assertRaises(ValueError):
            client.admit(
                {"records": [dict(doll, admission=pipe["admission"])]}, rows, order
            )


if __name__ == "__main__":
    unittest.main()
