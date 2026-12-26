"""Exercise the Market admission before generated providers are refreshed."""

import json
import unittest

import market_ware_item_profiles as wares


class MarketCombatProfiles(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        records = []
        wares.complete_records(wares.ROOT, records, wares.item_key)
        cls.rows = {
            int(row["production_binding"]["external_id"]): row for row in records
        }
        cls.capture = wares.load_capture(wares.ROOT)

    def test_replicas_and_tool_have_no_combat_or_equip_pattern(self):
        for first in (26001, 26032, 26062):
            for offset in range(12):
                identifier = first + offset
                with self.subTest(identifier=identifier):
                    basic = self.capture[identifier]["basic"]
                    self.assertIn("replica", basic["Description"])
                    self.check_noncombat(identifier)
                    weapon = self.rows[identifier]["semantics"]["weapon"]["value"]
                    if offset < 6:
                        cells, unit = basic["Attack"].split()
                        self.assertEqual(unit, "fields")
                        self.assertEqual(weapon["range"], wares.K(int(cells)))
                    else:
                        self.assertEqual(weapon["range"], wares.K(3))
        for identifier in (30194, 34331, 38642):
            with self.subTest(identifier=identifier):
                self.check_noncombat(identifier)

    def check_noncombat(self, identifier):
        semantics = self.rows[identifier]["semantics"]
        self.assertNotIn("equipment", semantics)
        weapon = semantics.get("weapon", {}).get("value", {})
        for field in ("attack", "defense", "extra_defense", "elemental"):
            self.assertNotIn("value", weapon.get(field, {}))

    def test_snowball_is_a_one_handed_missile(self):
        basic = self.capture[53855]["basic"]
        semantics = self.rows[53855]["semantics"]
        weapon = semantics["weapon"]["value"]
        self.assertEqual(basic["Weapon Type"], "missile")
        self.assertEqual(basic["Body Position"], "weapon hand")
        self.assertEqual(weapon["attack"], wares.K(int(basic["Attack"])))
        self.assertEqual(weapon["defense"], wares.K(int(basic["Defence"])))
        self.assertEqual(weapon["weapon_type"], wares.K("DISTANCE"))
        [pattern] = semantics["equipment"]["value"]["patterns"]["value"]
        self.assertEqual(pattern["primary_slot"], wares.K("WEAPON"))
        self.assertEqual(pattern["additional_reserved_slots"], wares.K([]))
        self.assertEqual(pattern["level"], wares.K(0))
        self.assertEqual(pattern["vocations"], wares.K([]))

    def test_familiar_cooldowns_are_milliseconds_on_the_selected_spells(self):
        catalog = json.loads(
            (
                wares.ROOT / "content/abilities/definitions/player-spells.json"
            ).read_bytes()
        )
        names = {row["bundle"]["spell"]["name"].lower() for row in catalog["bundles"]}
        for identifier in range(51270, 51275):
            with self.subTest(identifier=identifier):
                basic = self.capture[identifier]["basic"]
                name, effect = basic["Augments"].split(" -> ")
                spell = name.removeprefix("Summon ").lower()
                self.assertIn(spell, names)
                self.assertEqual(effect, "-300s cooldown")
                row = self.rows[identifier]
                self.assertEqual(
                    row["attributes"]["spell_augments"],
                    [{"spell": spell, "kind": "cooldown", "value": 300_000}],
                )
                self.assertEqual(row["semantics"]["temporal"], wares.NA)


if __name__ == "__main__":
    unittest.main()
