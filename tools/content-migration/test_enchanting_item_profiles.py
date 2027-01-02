import json
import unittest
from pathlib import Path

import enchanting_item_profiles as enchanting

ROOT = Path(__file__).resolve().parents[2]
PROFILES = "content/items/definitions/spell-native-profiles.json"


class EnchantingItemProfilesTest(unittest.TestCase):
    def test_every_charged_weapon_decays_to_its_plain_weapon(self):
        native = {
            row["production_definition"]["production_key"]: row
            for row in json.loads((ROOT / PROFILES).read_bytes())["records"]
        }
        expected = enchanting.spent_transforms(enchanting.load_overlay(ROOT))
        self.assertEqual(len(expected), len(enchanting.WEAPONS))
        for key, transform in expected.items():
            with self.subTest(key=key):
                self.assertEqual(native[key]["semantics"]["use_transform"], transform)
                [plain] = [
                    row["target"]["value"]["key"]
                    for row in transform["value"]["targets"]
                    if row["kind"] == "DECAY"
                ]
                self.assertTrue(native[plain]["admission"]["materializable"])


if __name__ == "__main__":
    unittest.main()
