import copy
import unittest
from collections import defaultdict
from unittest.mock import patch

import verify_item_delivery_reference as delivery


class ItemDeliveryReferenceTests(unittest.TestCase):
    def test_item_metadata_reports_native_items_and_holds_wheel_delivery(self):
        data = delivery.build_reference()
        self.assertFalse(data["runtime_admitted"])
        self.assertFalse(data["redistribution_authorized"])
        self.assertEqual(len(data["items"]), 18)
        self.assertEqual(
            {
                key: (
                    row["native_materializable_observed"],
                    row["native_stack_class_observed"],
                )
                for key, row in data["items"].items()
            },
            {
                f"oteryn:item.tibia.i{item_id}": (
                    True, "NonStackable" if item_id == 46627 else "StackCapable"
                )
                for item_id in (
                    *range(44602, 44614), *range(46625, 46628), *range(49371, 49374)
                )
            },
        )
        gems = [
            row
            for row in data["items"].values()
            if row["client_flags_observed"].get("flags.skillwheel_gem")
        ]
        self.assertEqual(len(gems), 15)
        self.assertEqual(
            {
                (
                    row["client_flags_observed"]["skillwheel_gem.vocation_id"],
                    row["client_flags_observed"]["skillwheel_gem.gem_quality_id"],
                )
                for row in gems
            },
            {(v, q) for v in range(5) for q in range(3)},
        )
        self.assertEqual(
            sum(
                row["client_flags_observed"].get("flags.cumulative", False)
                for row in data["items"].values()
            ),
            17,
        )
        self.assertEqual(
            data["native_trade_coverage"]["item_keys_with_declarations"], 18
        )
        regional_prices = delivery.read(
            delivery.REPO
            / "tools/content-schema/npc-authoring/regional-offer-prices.json"
        )
        corrections = defaultdict(dict)
        for service, evidence in regional_prices["services"].items():
            for row in evidence["prices"]:
                corrections[row["item"]][service, row["direction"]] = row["price"]
        for key, row in data["items"].items():
            corrected_prices = corrections[key]
            corrected_offers = []
            declarations = set()
            for offer in row["native_trade_declarations_observed"]:
                offer_key = (offer["service"], offer["direction"])
                if offer_key in corrected_prices:
                    corrected_offers.append((offer_key, offer["unit_price"]))
                else:
                    declarations.add((offer["direction"], offer["unit_price"]))
            self.assertCountEqual(corrected_offers, corrected_prices.items(), key)
            flags = row["client_flags_observed"]
            if flags.get("flags.skillwheel_gem"):
                quality = flags["skillwheel_gem.gem_quality_id"]
                expected = {("BuyFromPlayer", (2500, 5000, 10000)[quality])}
                # The Lootmonger's loot shop buys lesser gems for 1000 gold: Crystal
                # 201189f8 data/scripts/lib/shops.lua:1365-1368 (LootShopConfigTable,
                # opened by data-global/npc/the_lootmonger.lua:55). Its regular and
                # greater gem prices equal the ones above. The table lists only the
                # four lesser gems below, not the lesser monk gem i49371.
                if key in {
                    f"oteryn:item.tibia.i{item_id}"
                    for item_id in (44602, 44605, 44608, 44611)
                }:
                    expected.add(("BuyFromPlayer", 1000))
            else:
                expected = {
                    (
                        "SellToPlayer",
                        {
                            "oteryn:item.tibia.i46625": 750000,
                            "oteryn:item.tibia.i46626": 2250000,
                            "oteryn:item.tibia.i46627": 500,
                        }[key],
                    )
                }
            # Main also qualifies the Global NPC buyback prices for the two fragments.
            for fragment, price in (("i46625", 500), ("i46626", 2500)):
                if key == f"oteryn:item.tibia.{fragment}":
                    expected.add(("BuyFromPlayer", price))
            self.assertEqual(declarations, expected, key)
        coverage = data["client_icon_coverage"]
        self.assertEqual(
            [
                coverage[x]
                for x in (
                    "reference_crops",
                    "bindings",
                    "pixel_equal_fallback_crops",
                    "blocked_different_fallback_crops",
                )
            ],
            [205, 520, 189, 16],
        )

    def test_missing_native_identity_is_rejected(self):
        original = delivery.read

        def missing(path):
            value = original(path)
            if path.name == "items-25500-25999.json":
                value["records"] = [
                    row
                    for row in value["records"]
                    if row["definition"]["identity"]["key"]
                    != "oteryn:item.tibia.i44602"
                ]
            return value

        with (
            patch.object(delivery, "read", side_effect=missing),
            self.assertRaisesRegex(ValueError, "ITEM_DELIVERY_NATIVE_KEYS"),
        ):
            delivery.build_reference()

    def test_icon_coverage_cannot_reuse_drifting_manifest(self):
        original = delivery.read

        def drift(path):
            value = original(path)
            if path.name == "client-icon-manifest.json":
                value = copy.deepcopy(value)
                value["bindings"].pop(next(iter(value["bindings"])))
            return value

        with (
            patch.object(delivery, "read", side_effect=drift),
            self.assertRaisesRegex(ValueError, "ICON_MANIFEST_DRIFT"),
        ):
            delivery.build_reference()
