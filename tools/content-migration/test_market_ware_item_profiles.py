import copy
import hashlib
import json
import unittest

import forge_item_profiles
import market_ware_item_profiles as wares
from native_profile_composition import MAX_ITEM_PROFILE_BYTES, require_item_record_bound
from srx1_profile_updates import compact_item_record, encode_updates


class MarketWareItemProfilesTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.document, cls.bindings = wares.capture()
        cls.rows = wares.load_capture(wares.ROOT)
        cls.latest = json.loads((wares.ROOT / wares.LATEST).read_bytes())["items"]
        cls.definitions = []
        cls.authoring = {}
        wares.extend_definitions(wares.ROOT, cls.definitions, cls.authoring, cls.rows)
        cls.additions = []
        wares.complete_records(wares.ROOT, cls.additions, wares.item_key)
        cls.latest_keys = {wares.PREFIX + i for i in cls.latest}
        cls.additions = [
            r for r in cls.additions if wares.item_key(r) in cls.latest_keys
        ]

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
        # Before the coordinated build, exercise the same registration for the
        # entire new cohort. A partially published cohort must still fail.
        if self.latest_keys.isdisjoint(native):
            self.assertTrue(self.latest_keys.isdisjoint(wares.definitions(wares.ROOT)))
            native.update((wares.item_key(r), r) for r in self.additions)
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

    def test_latest_wares_have_canonical_and_native_facts(self):
        self.assertEqual(self.document["absent_from_client"], [])
        self.assertEqual(
            [row["identity"] for row in self.definitions],
            [wares.item_ref(int(i)) for i in sorted(self.latest)],
        )
        bindings = {row["external_id"]: row for row in self.bindings}
        weights = wares.capture_weights(self.rows)
        for definition in self.definitions:
            identity = definition["identity"]
            identifier = int(identity["key"].removeprefix(wares.PREFIX))
            record = self.record(identifier)
            basic = self.rows[identifier]["basic"]
            with self.subTest(identifier=identifier):
                self.assertEqual(
                    record["production_binding"], bindings[str(identifier)]
                )
                self.assertEqual(bindings[str(identifier)]["target"], identity)
                self.assertEqual(definition["semantics"], record["semantics"])
                self.assertEqual(
                    definition["stack_class"], record["admission"]["stack_class"]
                )
                self.assertTrue(definition["materializable"])
                sem = record["semantics"]
                self.assertEqual(
                    sem["physical"]["value"]["weight"], wares.K(weights[identifier])
                )
                self.assertEqual(
                    sem["presentation"]["value"]["description"],
                    wares.K(basic.get("Description", "")),
                )
                self.assertEqual(
                    sem["presentation"]["value"]["name"],
                    wares.K(self.latest[str(identifier)]["name"]),
                )
                if "Classification" in basic:
                    key = ("Item", identity["key"], identity["revision"])
                    self.assertEqual(
                        self.authoring[key]["forge"]["classification"],
                        int(basic["Classification"]),
                    )
        with self.assertRaisesRegex(ValueError, "DUPLICATE_DEFINITION"):
            wares.extend_definitions(
                wares.ROOT, self.definitions, self.authoring, self.rows
            )

    def test_second_bank_is_traceable_and_checks_identity(self):
        source = self.document["additional_client"]
        raw = (wares.ROOT / source["path"]).read_bytes()
        self.assertEqual(source["sha256"], hashlib.sha256(raw).hexdigest())
        self.assertEqual(
            source["appearances_sha256"], json.loads(raw)["appearances_sha256"]
        )
        self.assertEqual(source["items"].keys(), self.latest.keys())
        lines = raw.splitlines()
        capture = (wares.ROOT / source["cyclopedia"]).read_bytes().splitlines()
        for key, fact in source["items"].items():
            self.assertIn(f'"{key}"'.encode(), lines[fact["appearance_line"] - 1])
            self.assertEqual(
                json.loads(capture[fact["cyclopedia_line"] - 1])["id"], int(key)
            )
        metal = source["items"]["55335"]["flags"]
        self.assertEqual(metal["market.category"], 24)
        self.assertEqual(metal["npcsaledata.buy_price"], [1600] * 3)
        self.assertEqual(self.record(55335)["admission"]["stack_class"], "StackCapable")
        with self.assertRaisesRegex(ValueError, "APPEARANCE_CONFLICT"):
            wares.latest_objects({"55131": self.latest["55132"]}, self.rows)

    def test_new_equipment_and_unknown_expiry(self):
        boots = self.record(55131)
        self.assertEqual(boots["attributes"]["speed_bonus"], 20)
        self.assertEqual(boots["attributes"]["spell_augments"][0]["value"], 1200)
        self.assertEqual(boots["semantics"]["protection"]["value"]["armor"], wares.K(5))
        claws = self.record(55433)["semantics"]
        pattern = claws["equipment"]["value"]["patterns"]["value"][0]
        self.assertEqual(pattern["vocations"], wares.K(["MONK"]))
        self.assertEqual(pattern["level"], wares.K(150))
        self.assertEqual(pattern["additional_reserved_slots"], wares.K(["SHIELD"]))
        self.assertEqual(claws["weapon"]["value"]["attack"], wares.K(40))
        self.assertEqual(
            claws["skill_modifiers"]["value"]["modifiers"]["value"][0]["parameter"],
            wares.K({"kind": "ELEMENT", "value": "ENERGY"}),
        )
        self.assertEqual(
            self.record(55750)["semantics"]["container"]["value"]["capacity"],
            wares.K(6),
        )
        for identifier in (55236, 55242, 55244, 55555):
            ring = self.record(identifier)["semantics"]
            self.assertNotIn("temporal", ring)
            self.assertNotIn("use_transform", ring)
            self.assertIn(
                "Red Gullet", ring["presentation"]["value"]["description"]["value"]
            )

    def test_composed_profile_limits(self):
        base, starter, updates = [
            json.loads((wares.ROOT / path).read_bytes()) for path in wares.FRAGMENTS
        ]
        if self.latest_keys.isdisjoint(map(wares.item_key, base["records"])):
            definitions = {row["identity"]["key"]: row for row in self.definitions}
            owners = {
                key: {"definition": definitions[key], "authoring": owner}
                for (_, key, _), owner in self.authoring.items()
            }
            fresh = {
                "records": [
                    compact_item_record(r) for r in copy.deepcopy(self.additions)
                ]
            }
            forge_item_profiles.project(fresh, owners)
            base["records"].extend(fresh["records"])
        self.assertTrue(self.latest_keys.issubset(map(wares.item_key, base["records"])))
        require_item_record_bound(base, updates, starter)
        self.assertLessEqual(len(encode_updates(base)), MAX_ITEM_PROFILE_BYTES)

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
            self.assertNotIn("equipment", self.record(identifier)["semantics"])


if __name__ == "__main__":
    unittest.main()
