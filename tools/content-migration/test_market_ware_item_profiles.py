import json
import unittest

import market_ware_item_profiles as wares


class MarketWareItemProfilesTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.document, cls.bindings = wares.capture()
        cls.rows = wares.load_capture(wares.ROOT)

    def record(self, identifier):
        key = f"{wares.PREFIX}{identifier}"
        return next(r for r in self.document["records"] if wares.item_key(r) == key)

    def test_the_published_packet_is_reproducible(self):
        self.assertEqual(
            (wares.ROOT / wares.PACKET).read_bytes(), wares.encode(self.document)
        )
        self.assertEqual(
            json.loads((wares.ROOT / wares.BINDINGS).read_bytes()), self.bindings
        )

    def test_every_defined_global_ware_reaches_the_native_provider(self):
        native = {
            wares.item_key(row): row
            for path in wares.FRAGMENTS
            for row in json.loads((wares.ROOT / path).read_bytes())["records"]
        }
        missing = {
            *self.document["absent_from_client"],
            *self.document["without_definition"],
        }
        for row in self.document["records"]:
            key = wares.item_key(row)
            identifier = int(key.removeprefix(wares.PREFIX))
            with self.subTest(key=key):
                self.assertNotIn(identifier, missing)
                self.assertTrue(self.rows[identifier]["tradeable_in_market"])
                restrictions = native[key]["semantics"]["trade_restrictions"]
                self.assertEqual(restrictions["value"]["marketable"], wares.K(True))
                self.assertTrue(native[key]["admission"]["materializable"])

    def test_displayed_facts_come_from_the_global_client(self):
        crown = self.record(3011)["semantics"]["equipment"]["value"]["patterns"]
        self.assertEqual(crown["value"][0]["level"], wares.K(0))
        self.assertEqual(crown["value"][0]["vocations"], wares.K([]))
        ink_blade = self.record(51270)["semantics"]["equipment"]["value"]["patterns"]
        self.assertEqual(ink_blade["value"][0]["vocations"], wares.K(["KNIGHT"]))
        self.assertEqual(self.record(49176)["attributes"]["speed_bonus"], 25)
        # Global 12.50 oz replaces the donor's 9.50 oz.
        weight = self.record(2978)["semantics"]["physical"]["value"]["weight"]
        self.assertEqual(weight, wares.K(1250))

    def test_a_weapon_without_combat_facts_stays_unequippable(self):
        for identifier in (26001, 26007, 34331):
            [pattern] = self.record(identifier)["semantics"]["equipment"]["value"][
                "patterns"
            ]["value"]
            self.assertEqual(pattern["level"], wares.U)


if __name__ == "__main__":
    unittest.main()
