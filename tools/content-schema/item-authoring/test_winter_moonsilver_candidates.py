"""Check the staged Winter 2026 equipment through the Item authoring validator."""

import json
import unittest
from pathlib import Path

from lower_promotion_packet import item_field_values, typed_value
from validate_item import validate

ROOT = Path(__file__).resolve().parent


class CorruptedMoonsilverCandidates(unittest.TestCase):
    def test_all_vocations_have_valid_items_and_boss_drop_bindings(self):
        packet = json.loads(
            (ROOT / "samples/winter-2026-corrupted-moonsilver.json").read_bytes()
        )
        dependencies = json.loads(
            (ROOT / "item-dependencies-template.json").read_bytes()
        )
        expected = {
            55131: ("knight", "groundshaker", 1200, 5),
            55132: ("paladin", "ethereal barrage", 800, 4),
            55228: ("monk", "thousand fist blows", 1200, 3),
            55229: ("sorcerer", "death echo", 800, 12),
            55230: ("druid", "forked glacier", 800, 12),
        }
        self.assertCountEqual(
            [row["appearance_id"] for row in packet["records"]], expected.keys()
        )
        loot_keys = packet["boss_loot_evidence"]["equipment_drop_item_keys"]
        self.assertCountEqual(
            loot_keys, [row["canonical_item_key"] for row in packet["records"]]
        )
        for row in packet["records"]:
            appearance = row["appearance_id"]
            with self.subTest(appearance=appearance):
                item = row["item"]
                vocation, spell, value, armor = expected[appearance]
                self.assertEqual(validate(item, dependencies), ([], []))
                self.assertEqual(
                    item["identity"]["key"], f"candidate:wu26.item.{appearance}"
                )
                self.assertEqual(
                    row["canonical_item_key"], f"oteryn:item.tibia.i{appearance}"
                )
                lowered = {
                    field: typed_value(field, raw)[1]
                    for field, raw in item_field_values(item)
                }
                self.assertEqual(
                    lowered,
                    {
                        "presentation.name": {
                            "kind": "TEXT",
                            "value": item["display_name"],
                        },
                        "protection.armor": {"kind": "SIGNED_POINTS", "value": armor},
                    },
                )
                self.assertEqual(item["equipment"]["vocations"], [vocation])
                self.assertEqual(item["equipment"]["min_level"], 700)
                self.assertEqual(
                    row["spell_augments"],
                    [{"spell": spell, "kind": "critical_extra_damage", "value": value}],
                )
                holy = [
                    res
                    for res in item["protection"]["resistances"]
                    if res["damage_type"] == "holy"
                ]
                self.assertEqual(
                    holy,
                    [
                        {
                            "damage_type": "holy",
                            "reduction_percent": {"numerator": 4, "denominator": 1},
                            "scope": "direct",
                        }
                    ],
                )


if __name__ == "__main__":
    unittest.main()
