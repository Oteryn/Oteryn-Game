"""Global equipment values survive composition with the donor profiles."""

import json
import unittest

import equipped_combat_forge_profiles as combat
import item_detail_source_facts as details
import ranged_item_profiles as ranged
from import_cyclopedia_global import item_id, load_capture


class GlobalEquipmentValues(unittest.TestCase):
    def test_lion_claws_use_the_complete_client_critical_vector(self):
        document = json.loads(
            (
                ranged.ROOT
                / "tools/content-schema/native-gameplay/crystal-equipment-slice-4.json"
            ).read_bytes()
        )
        row = next(
            r
            for r in document["records"]
            if item_id(r["production_binding"]["target"]) == 50162
        )
        details.apply_global_item_values({"records": [row]}, load_capture(ranged.ROOT))
        modifiers = row["semantics"]["skill_modifiers"]["value"]["modifiers"]
        values = {
            m["kind"]: m["parameter"]["value"]["value"] for m in modifiers["value"]
        }
        self.assertNotIn("CRITICAL_HIT_DAMAGE", values)
        self.assertEqual(
            values["CRITICAL_HIT_CHANCE"], {"numerator": 5, "denominator": 1}
        )
        self.assertEqual(values["SKILL_FIST"], 4)
        self.assertEqual(values["ELEMENTAL_BOND"], "ENERGY")

    def test_ranged_overlay_uses_the_native_range_decisions(self):
        rows = json.loads(ranged.outputs()[ranged.RANGED_PROFILES])["records"]
        actual = {
            item_id(row["item"]): row["profile"]["range_cells"]
            for row in rows
            if item_id(row["item"]) in details.GLOBAL_WEAPON_RANGES
        }
        self.assertEqual(actual, details.GLOBAL_WEAPON_RANGES)

    def test_combat_overlay_preserves_global_weapon_ranges(self):
        capture = load_capture(ranged.ROOT)
        facts = combat.load_facts(ranged.ROOT)["combat"]
        for fact in facts:
            if fact["id"] in details.GLOBAL_WEAPON_RANGES:
                with self.subTest(item=fact["id"]):
                    self.assertEqual(
                        combat.global_combat(fact, capture)["range"],
                        details.GLOBAL_WEAPON_RANGES[fact["id"]],
                    )
