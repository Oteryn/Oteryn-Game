"""The R4 carried rewards must enter the native provider with accepted Item facts."""

import unittest

import inventory_grant_sources as grants
from grizzly_shop_profiles import accepted_first
from inventory_grant_profiles import inventory_admissible


class InventoryGrantSources(unittest.TestCase):
    def test_r4_rewards_are_exact_portable_items(self):
        definitions = grants.definitions(grants.ROOT)
        provider = {"records": []}
        grants.admit(
            grants.ROOT,
            provider,
            lambda row: row["production_definition"]["production_key"],
        )
        profiles = {
            row["production_definition"]["production_key"]: row
            for row in provider["records"]
        }
        for item, weight in (
            (20057, 100),
            (22190, 390),
            (22650, 390),
            (22651, 390),
            (25297, 510),
            (27498, 500),
            (28709, 180),
            (31370, 3200),
            (31372, 1600),
        ):
            with self.subTest(item=item):
                key = f"{grants.PREFIX}{item}"
                definition = definitions[key]
                profile = profiles[key]
                self.assertEqual(profile["production_binding"]["disposition"], "EXACT")
                self.assertEqual(
                    profile["production_binding"]["target"], definition["identity"]
                )
                self.assertTrue(inventory_admissible(profile))
                self.assertEqual(profile["admission"]["stack_class"], "NonStackable")
                facts = profile["semantics"]
                self.assertEqual(accepted_first(definition["semantics"], facts), facts)
                physical = facts["physical"]["value"]
                for field, value in (
                    ("movable", True),
                    ("pickupable", True),
                    ("weight", weight),
                ):
                    self.assertEqual(
                        physical[field], {"state": "KNOWN", "value": value}
                    )

        temporal = profiles[f"{grants.PREFIX}25297"]["semantics"]["temporal"]["value"]
        self.assertEqual(temporal["duration"]["value"], 300_000)
        self.assertEqual(
            temporal["decay_target"]["value"]["key"], f"{grants.PREFIX}25296"
        )


if __name__ == "__main__":
    unittest.main()
