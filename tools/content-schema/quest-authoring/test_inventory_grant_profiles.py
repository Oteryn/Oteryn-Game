"""Inventory grants must resolve to profiles accepted by the native Item owner."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "content-migration"))
import inventory_grant_profiles as inventory


class InventoryGrantProfiles(unittest.TestCase):
    def test_fixture_and_content_grants_have_admissible_item_profiles(self):
        self.assertEqual(inventory.missing_inventory_profiles(), {})

    def test_rootthing_and_cradle_bodies_have_canonical_ground_profiles(self):
        index, profiles = inventory.profile_index(inventory.ROOT)
        for number in (2184, 48397, 48402):
            key = f"oteryn:item.tibia.i{number}"
            with self.subTest(key=key):
                self.assertEqual(index[key], "definition-r1")
                admission = profiles[key, index[key]]["admission"]
                self.assertTrue(admission["materializable"])
                self.assertEqual(admission["legal_destinations"], ["Ground"])

    def test_adventurers_stone_has_a_nonstackable_inventory_profile(self):
        index, profiles = inventory.profile_index(inventory.ROOT)
        key = "oteryn:item.tibia.i16277"
        self.assertEqual(index[key], "definition-r1")
        profile = profiles.get((key, index[key]))
        self.assertTrue(inventory.inventory_admissible(profile))
        self.assertEqual(profile["admission"]["stack_class"], "NonStackable")
        self.assertEqual(profile["semantics"]["physical"]["value"]["weight"], {
            "state": "KNOWN", "value": 30,
        })
