"""Exercise the named shop sources before rebuilding the world projections."""

import json
import tempfile
import unittest
from collections import Counter
from pathlib import Path

import import_cyclopedia_global as client

ROOT = Path(__file__).resolve().parents[2]


def read(relative):
    return json.loads((ROOT / relative).read_bytes())


class QualifiedShops(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows = client.load_capture(ROOT)

    def test_currency_fluids_and_both_shifts(self):
        names = {
            "coco",
            "dane",
            "jimbin",
            "jimbin_beer",
            "karl",
            "wes_the_blacksmith_day",
            "wes_the_blacksmith_night",
        }
        records = [
            row["declaration"]
            for family in ("npcs/definitions", "services/trade")
            for shard in read(f"content/{family}/index.json")["shards"]
            for row in read(shard)["records"]
            if row["declaration"]["identity"]["key"].split(".")[-1] in names
        ]
        ids = {2875, 2880, 48249, 48250, 50181, *range(45639, 45645)}
        reference = {
            "records": [
                {
                    "identity": {
                        "family": "Item",
                        "key": f"oteryn:item.tibia.i{i}",
                        "revision": "definition-r1",
                    }
                }
                for i in ids
            ]
        }
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "definitions/declarations.json"
            path.parent.mkdir()
            path.write_text(json.dumps({"records": records}))

            def install():
                return client.apply_trade_source(
                    Path(root), self.rows, reference, Counter()
                )["records"]

            first = install()
            self.assertEqual(first, install())
        by_key = {r["identity"]["key"]: r for r in first}

        def stock(name):
            return [
                (
                    client.item_id(o["item"]),
                    o["direction"],
                    o["unit_price"],
                    client.item_id(o["currency"]) if "currency" in o else None,
                    o.get("sub_type"),
                )
                for ref in by_key["oteryn:npc." + name]["services"]
                for o in by_key[ref["key"]]["offers"]
            ]

        self.assertCountEqual(
            stock("coco"),
            [
                (i, "SellToPlayer", q["price"], q["currency_object_type_id"], None)
                for i in range(45639, 45645)
                for q in self.rows[i]["npc_buy_from"]
                if q["npc"] == "Coco"
            ],
        )
        self.assertEqual(stock("dane"), [(2875, "SellToPlayer", 5, None, 12)])
        self.assertCountEqual(
            stock("jimbin"),
            [(2880, "SellToPlayer", 1, None, 1), (2880, "SellToPlayer", 2, None, 3)],
        )
        # subtype_trades.rs:130-180 restores the other held fluid variants.
        for name, expected in (("dane", {(1, 2), (9, 4)}), ("karl", {(3, 20)})):
            fields = by_key[client.TRADE_PREFIX + name]["fields"]
            restored = [
                json.loads(f["value"]["value"])["old_native_offer"]
                for f in fields
                if "held_" in f["field_path"]
            ]
            self.assertTrue(
                expected
                <= {
                    (o.get("sub_type", o.get("count")), o["unit_price"])
                    for o in restored
                }
            )
        wes = [
            (i, direction, q["price"], None, None)
            for i, row in self.rows.items()
            if row["id"] == i
            for field, direction in client.TRADE_DIRECTIONS.items()
            for q in row.get(field, [])
            if q["npc"] == "Wes the Blacksmith"
        ]
        for shift in ("day", "night"):
            self.assertCountEqual(stock("wes_the_blacksmith_" + shift), wes)

    def test_special_shops_do_not_fall_back_to_gold(self):
        held = client.shop_held_npcs(ROOT)
        for npc in (
            "the_bone_master",
            "the_dream_master",
            "cillia",
            "grizzly_adams",
            "gnomux",
            "ruprecht",
            "domizian",
            "chip",
            "jondrin",
            "smaralda",
            "gerib",
            "kaya",
            "lokur",
            "jorge",
            "theodora",
            "minzy",
            "ash_sentry",
            "proprietor_piers",
            "tik_hi_tak_he",
            "hireling",
        ):
            self.assertIn(client.npc_name(npc), held)
        for npc, items in (("kiru", range(53168, 53173)), ("toffee", (48179, 48544))):
            self.assertEqual(
                client.CAPTURE_SHOP_LEFT_OUT[client.TRADE_PREFIX + npc],
                frozenset(items),
            )

    def test_order_prices_are_rank_gated(self):
        shops = read("content/quests/authoring/ape-city-and-beginning-shops.json")[
            "shops"
        ]
        for npc, order in (
            ("the_bone_master", "brotherhood"),
            ("the_dream_master", "nightmare"),
        ):
            (shop,) = [s for s in shops if s["npc"] == "oteryn:npc." + npc]
            self.assertEqual(len(shop["offers"]), 2)
            for offer, item, minimum in zip(
                shop["offers"], (5944, 6499), (1, 4), strict=True
            ):
                (gate,) = offer["requirements"]
                self.assertEqual(
                    gate["track"],
                    f"oteryn:quest-progress/quest/u7_9/{order}_outfits/outfits",
                )
                self.assertEqual(
                    (gate["initial"], gate["minimum"], gate["maximum"]), (0, minimum, 4)
                )
                self.assertEqual(client.item_id(offer["item"]), item)
                self.assertEqual(offer["direction"], "BuyFromPlayer")
                self.assertIn(
                    (npc, offer["unit_price"]),
                    [
                        (q["npc"].lower().replace(" ", "_"), q["price"])
                        for q in self.rows[item]["npc_sell_to"]
                    ],
                )

    def test_domizian_complete_capture_under_existing_unlock(self):
        shops = read("imports/tibiawiki/npc-trade-prices/quest-shops.json")["shops"]
        (shop,) = [s for s in shops if s["npc"] == "oteryn:npc.domizian"]
        self.assertCountEqual(
            [(o["item"], o["direction"], o["price"]) for o in shop["offers"]],
            [
                (f"oteryn:item.tibia.i{i}", "BuyFromPlayer", q["price"])
                for i, r in self.rows.items()
                if i == r["id"]
                for q in r.get("npc_sell_to", [])
                if q["npc"] == "Domizian"
            ],
        )
