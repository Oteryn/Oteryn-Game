import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import build_runtime_catalogue as runtime


class RuntimeCatalogueTests(unittest.TestCase):
    def test_committed_charm_entitlement_needs_no_item(self):
        self.assertEqual(runtime.check(), [])

    def test_profiles_of_every_file_are_offered_and_none_twice(self):
        items = runtime.stackable_items()
        extract = json.loads(runtime.CRYSTAL_STACKS.read_bytes())["offers"]
        packs = {
            (row["item_key"].rsplit(".i", 1)[1], row["count"]): row["price"]
            for row in extract
            if row["item_key"].rsplit(".i", 1)[1] in ("53162", "53163", "53164")
        }
        self.assertEqual(
            packs,
            {
                ("53162", 100): 17,
                ("53162", 250): 40,
                ("53163", 100): 26,
                ("53163", 250): 61,
                ("53164", 100): 49,
                ("53164", 250): 116,
            },
        )
        catalogue = runtime.with_stack_offers(
            json.loads(runtime.OUT.read_bytes()), items
        )
        offer = next(
            row
            for row in catalogue["offers"]
            if row["key"] == "store:distilled-superior-mana-potion-250"
        )
        self.assertEqual(
            [part["count"] for part in (offer["item"], *offer["more_items"])],
            [100, 100, 50],
        )
        with (
            patch.object(runtime, "PROFILES", (runtime.PROFILES[1],) * 2),
            self.assertRaisesRegex(ValueError, "two native item profiles"),
        ):
            runtime.profile_records()

    def test_the_refresh_command_leaves_nothing_to_regenerate(self):
        with tempfile.TemporaryDirectory() as directory:
            patches = []
            for name in ("OUT", "PLATFORM_OUT", "COSMETICS", "COSMETIC_COHORT"):
                source = getattr(runtime, name)
                copy = Path(directory) / source.name
                copy.write_bytes(source.read_bytes())
                patches.append(patch.object(runtime, name, copy))
            command = ["build_runtime_catalogue.py", "--refresh-owner-offers"]
            with (
                patches[0],
                patches[1],
                patches[2],
                patches[3],
                patch("sys.argv", command),
            ):
                self.assertEqual(runtime.main(), 0)
                offers = {
                    row["offer_key"]: row["unit_price"]
                    for row in json.loads(runtime.PLATFORM_OUT.read_bytes())["offers"]
                }
        self.assertEqual(offers["store:distilled-ultimate-mana-potion-250"], "116")

    def test_a_mount_is_offered_once_its_native_look_exists(self):
        cosmetics = json.loads(runtime.COSMETICS.read_bytes())
        cohort = json.loads(runtime.COSMETIC_COHORT.read_bytes())
        lion = "oteryn:content.mount.guardian_lion"
        added, retained, missing = runtime.with_mount_offers(
            cosmetics, cohort, {lion: 1935}
        )
        offer = next(
            row for row in added["offers"] if row["key"] == "store:mount:guardian-lion"
        )
        self.assertEqual((offer["price"], offer["unlock_key"]), (870, lion))
        self.assertEqual(added["source"]["mount_looks"][lion], 1935)
        self.assertIn(offer["key"], [row["offer_key"] for row in retained])
        self.assertEqual(missing, ["store:mount:djinntaur", "store:mount:flame-bear"])
        again = runtime.with_mount_offers(added, retained, {lion: 1935})
        self.assertEqual(again, (added, retained, missing))
        # A native mount with another look is another mount.
        self.assertEqual(
            runtime.with_mount_offers(cosmetics, cohort, {lion: 1})[:2],
            (cosmetics, cohort),
        )

    def test_charm_entitlement_still_requires_valid_price_and_currency(self):
        for field, value, message in (
            ("price", 0, "price or currency"),
            ("currency", "GOLD", "price or currency"),
            ("item", {"key": "unexpected"}, "entitlement cannot deliver an item"),
        ):
            with self.subTest(field=field), tempfile.TemporaryDirectory() as directory:
                catalogue = json.loads(runtime.OUT.read_text(encoding="utf-8"))
                offer = next(
                    row
                    for row in catalogue["offers"]
                    if row["key"] == "store:charm-expansion"
                )
                offer[field] = value
                path = Path(directory) / "catalogue.json"
                path.write_text(json.dumps(catalogue), encoding="utf-8")
                with patch.object(runtime, "OUT", path):
                    self.assertIn(f"store:charm-expansion: {message}", runtime.check())

    def test_platform_activation_keeps_premium_web_offers(self):
        # Platform's catalog_tests derives a valid Premium Time import this way.
        fixture = (
            runtime.ROOT
            / "docs/contracts/fixtures/store-price-list-v1/price-list.valid.json"
        )
        active = json.loads(
            fixture.read_text(encoding="utf-8").replace("ITEM", "PREMIUM_TIME")
        )
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory) / "active.json"
            base.write_text(json.dumps(active))
            with patch.object(
                runtime, "PLATFORM_OUT", Path(directory) / "combined.json"
            ):
                with patch(
                    "sys.argv",
                    ["build_runtime_catalogue.py", "--platform-base", str(base)],
                ):
                    self.assertEqual(runtime.main(), 0)
                imported = json.loads(runtime.PLATFORM_OUT.read_bytes())
        web_offers = [
            offer
            for offer in imported["offers"]
            if offer["purchasable"]
            and all(unit["unit_kind"] == "PREMIUM_TIME" for unit in offer["units"])
        ]
        self.assertEqual(web_offers, active["offers"])

    def test_price_refresh_retains_the_previous_combined_import(self):
        fixture = (
            runtime.ROOT
            / "docs/contracts/fixtures/store-price-list-v1/price-list.valid.json"
        )
        active = json.loads(
            fixture.read_text(encoding="utf-8").replace("ITEM", "PREMIUM_TIME")
        )
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory) / "active.json"
            combined = Path(directory) / "combined.json"
            retained = Path(directory) / "platform-predecessors.json"
            base.write_text(json.dumps(active))
            with (
                patch.object(runtime, "PLATFORM_OUT", combined),
                patch(
                    "sys.argv",
                    ["build_runtime_catalogue.py", "--platform-base", str(base)],
                ),
            ):
                self.assertEqual(runtime.main(), 0)
                original = combined.read_text()
                offer = active["offers"][0]
                offer["unit_price"] = str(int(offer["unit_price"]) + 1)
                base.write_text(json.dumps(active))
                self.assertEqual(runtime.main(), 0)
                self.assertNotEqual(combined.read_text(), original)
                self.assertIn(original, json.loads(retained.read_bytes()))

    def test_active_catalogue_lists_the_agreed_premium_time_offers(self):
        # Platform activates these exact bytes together with Game (store-v1.md).
        active = runtime.PLATFORM_OUT.read_bytes()
        self.assertEqual(
            hashlib.sha256(active).hexdigest(),
            "e3e895b9ea274f05dce796aba424fa956a6b0818f78ba8f82b7e97ae641f552f",
        )
        offers = json.loads(active)["offers"]
        premium = [row for row in offers if row["offer_key"].startswith("premium-")]
        self.assertEqual(
            {
                row["offer_key"]: (row["unit_price"], row["units"][0]["quantity"])
                for row in premium
            },
            {
                "premium-30d": ("250", 30),
                "premium-90d": ("750", 90),
                "premium-180d": ("1500", 180),
                "premium-360d": ("3000", 360),
            },
        )

    def test_refresh_without_a_base_keeps_the_premium_time_offers(self):
        with tempfile.TemporaryDirectory() as directory:
            combined = Path(directory) / "platform-catalogue.json"
            catalogue = Path(directory) / "catalogue.json"
            active = runtime.PLATFORM_OUT.read_bytes()
            combined.write_bytes(active)
            catalogue.write_bytes(runtime.OUT.read_bytes())
            cosmetics = Path(directory) / "cosmetics.json"
            cosmetics.write_bytes(runtime.COSMETICS.read_bytes())
            cohort = Path(directory) / "s06-global-offers.json"
            cohort.write_bytes(runtime.COSMETIC_COHORT.read_bytes())
            with (
                patch.object(runtime, "PLATFORM_OUT", combined),
                patch.object(runtime, "OUT", catalogue),
                patch.object(runtime, "COSMETICS", cosmetics),
                patch.object(runtime, "COSMETIC_COHORT", cohort),
                patch(
                    "sys.argv", ["build_runtime_catalogue.py", "--refresh-owner-offers"]
                ),
            ):
                self.assertEqual(runtime.main(), 0)
            self.assertEqual(combined.read_bytes(), active)

    def test_platform_only_creates_claims_for_physical_inbox_deliveries(self):
        catalogue = json.loads(runtime.OUT.read_bytes())
        prey = next(
            row
            for row in catalogue["offers"]
            if row["key"] == "store:prey-list-expansion"
        )
        charm = next(
            row for row in catalogue["offers"] if row["key"] == "store:charm-expansion"
        )
        prey.update(enabled=True, price=charm["price"])
        imported = {
            row["offer_key"]: row["units"][0]["unit_kind"]
            for row in json.loads(runtime.platform_catalogue(catalogue))["offers"]
        }
        for document in (
            catalogue,
            json.loads(runtime.OUT.with_name("hirelings.json").read_bytes()),
        ):
            for row in document["offers"]:
                with self.subTest(key=row["key"]):
                    # Platform creates CLAIM for each committed ITEM delivery.
                    self.assertEqual(imported[row["key"]] == "ITEM", "item" in row)

    def test_house_offers_name_every_piece_for_platform(self):
        catalogue = json.loads(runtime.OUT.read_bytes())
        extract = json.loads(runtime.CRYSTAL_HOUSE.read_bytes())
        imported = {
            row["offer_key"]: row["units"]
            for row in json.loads(runtime.PLATFORM_OUT.read_bytes())["offers"]
        }
        keys = catalogue["source"]["house_items"]["offer_keys"]
        self.assertEqual(len(keys), len(extract["offers"]))
        self.assertEqual(
            [unit["grant_key"] for unit in imported["store:house:flower-bed"]],
            ["oteryn:item.tibia.i39788", "oteryn:item.tibia.i39789"],
        )
        self.assertEqual(
            sum(len(imported[key]) for key in keys),
            sum(len(row["item_keys"]) for row in extract["offers"]),
        )

    def test_platform_import_matches_all_blessing_grants(self):
        ruleset = runtime.ROOT / "rulesets/character/blessings/catalogue.json"
        blessings = json.loads(ruleset.read_bytes())["blessings"]
        catalogue = json.loads(runtime.OUT.read_bytes())
        imported = {
            row["offer_key"]: row
            for row in json.loads(runtime.platform_catalogue(catalogue))["offers"]
        }
        for blessing in blessings:
            storage_key = blessing["storage_key"]
            key = "store:blessing:" + storage_key.removeprefix("oteryn:blessing.")
            with self.subTest(key=key):
                self.assertIn(key, imported)
                self.assertEqual(
                    imported[key],
                    {
                        "offer_key": key,
                        "currency": "COINS",
                        "unit_price": str(blessing["store_tibia_coins"]),
                        "max_quantity": 1,
                        "purchasable": True,
                        "units": [
                            {
                                "product_id": "oteryn.store.character_service",
                                "product_version": "1",
                                "unit_kind": "SERVICE",
                                "grant_key": f"store-blessing:{storage_key}",
                                "grant_revision": "1",
                                "quantity": 1,
                            }
                        ],
                    },
                )
