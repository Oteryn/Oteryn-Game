#!/usr/bin/env python3
"""Captured Global client weights survive legacy regeneration (ITEMGLOB)."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import import_cyclopedia_global as cyclopedia


def definition(key, weight, state="KNOWN"):
    value = (
        {"weight": {"state": "KNOWN", "value": weight}} if state == "KNOWN" else None
    )
    physical = {"state": state, "value": value} if value else {"state": state}
    return {
        "identity": {"family": "Item", "key": key},
        "semantics": {"physical": physical},
    }


class ClientWeightAdmission(unittest.TestCase):
    def test_capture_weights_match_client(self):
        weights = cyclopedia.load_weights(ROOT)
        for identifier, expected in {
            283: 100,
            284: 135,
            285: 75,
            3031: 1,
            3035: 10,
            3043: 10,
            9147: 100,
            19371: 1700,
            25729: 200,
            25730: 200,
        }.items():
            with self.subTest(identifier=identifier):
                self.assertEqual(weights[identifier], expected)
        self.assertEqual(weights[7439], 290)
        self.assertEqual(weights[7443], 290)

    def test_fireworks_rockets_keep_direct_client_weights_in_event_and_selected_profiles(self):
        rocket_ids = {37448, 37452, 37455, 37456, 37459}
        capture = cyclopedia.load_capture(ROOT)
        weights = cyclopedia.capture_weights(capture)
        for identifier in sorted(rocket_ids):
            with self.subTest(identifier=identifier):
                self.assertEqual(capture[identifier]["id"], identifier)
                self.assertEqual(capture[identifier]["basic"]["Weight"], "1.00 oz")
                self.assertEqual(weights[identifier], 100)

        paths = (
            "tools/content-schema/native-gameplay/event-item-profiles.json",
            "content/items/definitions/spell-native-profiles.json",
        )
        expected = [(identifier, weights[identifier]) for identifier in sorted(rocket_ids)]
        for path in paths:
            with self.subTest(path=path):
                document = json.loads((ROOT / path).read_bytes())
                actual = sorted(
                    (identifier, weight["value"])
                    for identifier, weight in cyclopedia._overlay_profiles(document["records"])
                    if identifier in rocket_ids
                )
                self.assertEqual(actual, expected)

    def test_legacy_weight_is_replaced_and_unknown_is_left(self):
        records = [
            definition("oteryn:item.tibia.i7439", 200),
            definition("oteryn:item.tibia.i7443", 200, state="UNKNOWN"),
            definition("oteryn:item.tibia.i999999999", 7),
        ]
        cyclopedia.apply_admissions(records, ROOT)
        self.assertEqual(
            records[0]["semantics"]["physical"]["value"]["weight"],
            {"state": "KNOWN", "value": 290},
        )
        self.assertEqual(records[1]["semantics"]["physical"], {"state": "UNKNOWN"})
        self.assertEqual(
            records[2]["semantics"]["physical"]["value"]["weight"]["value"], 7
        )

    def test_only_weight_changed_accepts_weight_leaf_alone(self):
        before = definition("oteryn:item.tibia.i7439", 200)
        after = definition("oteryn:item.tibia.i7439", 290)
        self.assertTrue(cyclopedia.only_weight_changed(before, after))
        after["identity"]["key"] = "other"
        self.assertFalse(cyclopedia.only_weight_changed(before, after))
        self.assertFalse(
            cyclopedia.only_weight_changed(
                definition("k", 1, state="UNKNOWN"), definition("k", 2)
            )
        )

    def test_generated_tree_carries_client_weights(self):
        weights = cyclopedia.load_weights(ROOT)
        stale = []
        for path in sorted((ROOT / "content/items/definitions").glob("items-*.json")):
            for row in json.loads(path.read_bytes())["records"]:
                probe = json.loads(json.dumps(row["definition"]))
                if cyclopedia.apply_weight(probe, weights):
                    stale.append(row["definition"]["identity"]["key"])
        self.assertEqual(stale, [])

    def test_generated_native_profiles_carry_client_weights(self):
        weights = cyclopedia.load_weights(ROOT)
        document = json.loads(
            (ROOT / "content/items/definitions/spell-native-profiles.json").read_bytes()
        )
        stale = [
            identifier
            for identifier, weight in cyclopedia._overlay_profiles(document["records"])
            if identifier in weights and weights[identifier] != weight["value"]
        ]
        self.assertEqual(stale, [])

    def test_final_registration_preserves_closed_client_weight_overrides(self):
        import register_spell_families

        path = "content/items/definitions/spell-native-profiles.json"
        for document in (
            json.loads(register_spell_families.outputs(ROOT, include_prey=False)[path]),
            json.loads((ROOT / path).read_bytes()),
        ):
            expected = {46626: 10, 37459: 100, 37452: 100, 37448: 100}
            actual = {
                identifier: weight["value"]
                for identifier, weight in cyclopedia._overlay_profiles(document["records"])
                if identifier in expected
            }
            self.assertEqual(actual, expected)

    def test_overlay_refresh_preserves_donor_captures(self):
        record = {
            "production_definition": {"production_key": "oteryn:item.tibia.i3031"},
            "semantics": {
                "physical": {
                    "state": "KNOWN",
                    "value": {"weight": {"state": "KNOWN", "value": 1}},
                }
            },
        }
        raw = (json.dumps({"records": [record]}, indent=2) + "\n").encode()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            overlays = root / cyclopedia.OVERLAY_DIR
            overlays.mkdir(parents=True)
            captures = [
                overlays / name
                for name in (
                    "boss-reward-item-profiles.json",
                    "hireling-item-profiles.json",
                    "soulpit-echo-item-profiles.json",
                    "writing-item-profiles.json",
                )
            ]
            coins = overlays / "coin-item-profiles.json"
            for capture in captures:
                capture.write_bytes(raw)
            coins.write_bytes(raw)
            self.assertEqual(
                cyclopedia.apply_overlay_weights(root, {3031: 10}),
                {"coin-item-profiles.json": 1},
            )
            for capture in captures:
                self.assertEqual(capture.read_bytes(), raw)
            self.assertEqual(
                json.loads(coins.read_bytes())["records"][0]["semantics"]["physical"][
                    "value"
                ]["weight"]["value"],
                10,
            )

    def test_overlay_refresh_does_not_require_current_creature_shards(self):
        import compose_monster_current_sources as composition
        import register_spell_families as registration

        with (
            patch.object(composition, "compose", side_effect=ValueError("stale Creature shards")),
            patch.object(cyclopedia, "apply_overlay_weights", return_value={}),
            patch.object(Path, "write_text", autospec=True) as write,
        ):
            self.assertEqual(cyclopedia.refresh_overlay_weights(ROOT, cyclopedia.load_weights(ROOT)), {})

        receipts = [ROOT / registration.COIN_PROFILES, ROOT / registration.DOOR_PROFILES]
        self.assertEqual([call.args[0] for call in write.call_args_list], receipts)
        for path, updated in (call.args for call in write.call_args_list):
            self.assertEqual(json.loads(updated), json.loads(path.read_bytes()))

    def test_profile_weights_replace_known_weight_only(self):
        record = {
            "production_definition": {"production_key": "oteryn:item.tibia.i7439"},
            "semantics": {
                "physical": {
                    "state": "KNOWN",
                    "value": {
                        "weight": {"state": "KNOWN", "value": 200},
                        "movable": {"state": "KNOWN", "value": True},
                    },
                }
            },
        }
        cyclopedia.apply_profile_weights([record], ROOT)
        self.assertEqual(
            record["semantics"]["physical"]["value"],
            {
                "weight": {"state": "KNOWN", "value": 290},
                "movable": {"state": "KNOWN", "value": True},
            },
        )


class SharedDetailsGeneration(unittest.TestCase):
    def test_shared_item_rebuild_replays_authoring_and_relations(self):
        from unittest.mock import patch

        import world_project_v2_to_tree as tree

        with (
            patch.object(tree, "write") as write,
            patch.object(tree, "write_registry"),
            patch.object(Path, "write_bytes"),
            patch.object(Path, "unlink"),
        ):
            self.assertEqual(tree.main(items_only=True), 0)
        outputs = {call.args[0]: call.args[1] for call in write.call_args_list}
        armor = next(
            row
            for shard in outputs["content/items/index.json"]["shards"]
            for row in outputs[shard]["records"]
            if row["definition"]["identity"]["key"] == "oteryn:item.tibia.i3361"
        )
        self.assertEqual(
            armor["authoring"]["forge"], {"classification": 1, "max_tier": 1}
        )
        for name in ("taxonomy", "relations"):
            relative = f"content/items/{name}/items.json"
            self.assertEqual(
                outputs[relative], json.loads((ROOT / relative).read_bytes())
            )

    def test_no_unqualified_fluid_quotes_in_trade_projection(self):
        ahmet = next(
            row["declaration"]
            for shard in sorted((ROOT / "content/services/trade").glob("trade-*.json"))
            for row in json.loads(shard.read_bytes())["records"]
            if row["declaration"]["identity"]["key"] == "oteryn:service.trade.ahmet"
        )
        self.assertFalse(
            any(
                row["item"]["key"] == "oteryn:item.tibia.i2874"
                and row.get("sub_type") is None
                for row in ahmet["offers"]
            )
        )

    def test_a_shop_never_gains_a_second_row_for_an_alias(self):
        rows = cyclopedia.load_capture(ROOT)
        ref = {"family": "Item", "revision": "definition-r1"}
        identities = {i: {**ref, "key": f"oteryn:item.tibia.i{i}"} for i in (2920, 2922)}
        shop = "oteryn:service.trade.ahmet"
        offer = {"item": identities[2920], "direction": "SellToPlayer", "unit_price": 2}
        declarations = [
            {"kind": "NPC", "identity": {"key": "oteryn:npc.ahmet"}, "services": [{"key": shop}]},
            {"kind": "Service", "identity": {"key": shop}, "offers": [offer]},
        ]
        cyclopedia.apply_trades(
            declarations, {i: rows[i] for i in identities}, identities, cyclopedia.Counter()
        )
        sold = [o["item"]["key"] for o in declarations[1]["offers"]]
        self.assertEqual(sold, ["oteryn:item.tibia.i2920"])

    def test_capture_creates_only_unheld_gold_shops(self):
        ref = {"family": "Item", "revision": "definition-r1"}
        identities = {
            i: {**ref, "key": f"oteryn:item.tibia.i{i}"} for i in (3031, 3507, 53168)
        }

        def quote(npc, **extra):
            return {"npc": npc, "price": 2, **extra}

        rows = {
            3507: {
                "id": 3507,
                "npc_buy_from": [
                    quote("Kiru"),
                    quote("Cillia"),
                    quote("Jorge", currency_object_type_id=3031),
                ],
            },
            # CAPTURE_SHOP_LEFT_OUT: Kiru's new shop leaves it out.
            53168: {"id": 53168, "npc_buy_from": [quote("Kiru")]},
        }
        declarations = [
            {
                "kind": "NPC",
                "identity": {"key": f"oteryn:npc.{name}"},
                "services": [],
            }
            for name in ("cillia", "jorge", "kiru")
        ]
        # The second pass meets the shop it created and must leave it as it is.
        for _ in range(2):
            cyclopedia.apply_trades(
                declarations,
                rows,
                identities,
                cyclopedia.Counter(),
                cyclopedia.shop_held_npcs(ROOT),
            )
        shops = [d for d in declarations if d["kind"] == "Service"]
        self.assertEqual(
            [d["identity"]["key"] for d in shops], ["oteryn:service.trade.kiru"]
        )
        self.assertEqual([o["unit_price"] for o in shops[0]["offers"]], [2])
        self.assertEqual(
            [[r["key"] for r in d["services"]] for d in declarations[:3]],
            [[], [], ["oteryn:service.trade.kiru"]],
        )

    def test_older_shop_takes_the_storm_arrow_quote(self):
        # A package built from its predecessor must sell what the tracked one sells.
        ref = {"family": "Item", "revision": "definition-r1"}
        identities = {i: {**ref, "key": f"oteryn:item.tibia.i{i}"} for i in (3447, 53168)}
        shop = "oteryn:service.trade.willard"
        arrow = {"item": identities[3447], "direction": "SellToPlayer", "unit_price": 3}
        declarations = [
            {
                "kind": "NPC",
                "identity": {"key": "oteryn:npc.willard"},
                "services": [{"key": shop}],
            },
            {"kind": "Service", "identity": {"key": shop}, "offers": [arrow]},
        ]
        rows = {53168: {"id": 53168, "npc_buy_from": [{"npc": "Willard", "price": 45}]}}
        cyclopedia.apply_trades(declarations, rows, identities, cyclopedia.Counter())
        self.assertEqual(
            {o["item"]["key"]: o["unit_price"] for o in declarations[1]["offers"]},
            {"oteryn:item.tibia.i3447": 3, "oteryn:item.tibia.i53168": 45},
        )

    def test_capture_shop_holds_reach_the_importer(self):
        held = cyclopedia.shop_held_npcs(ROOT)
        for name in cyclopedia.CAPTURE_SHOP_HELD:
            self.assertIn(cyclopedia.npc_name(name), held)

    def test_weak_ammunition_takes_the_wiki_attack(self):
        import item_detail_source_facts

        raw = (ROOT / "content/items/definitions/spell-native-profiles.json").read_bytes()
        keys = {"oteryn:item.tibia.i22046", "oteryn:item.tibia.i22050"}
        profiles = {
            "records": [
                row
                for row in json.loads(raw)["records"]
                if row["production_definition"]["production_key"] in keys
            ]
        }
        item_detail_source_facts.apply_global_item_values(profiles, {})
        self.assertEqual(
            [
                (
                    row["semantics"]["weapon"]["value"]["attack"]["value"],
                    row["authoring"]["ranged"]["attack"],
                )
                for row in sorted(
                    profiles["records"],
                    key=lambda row: row["production_definition"]["production_key"],
                )
            ],
            [(24, 24), (16, 16)],
        )

    def test_baltim_wrap_quote_has_exact_full_charge_evidence(self):
        baltim = next(
            row["declaration"]
            for shard in sorted((ROOT / "content/services/trade").glob("trade-*.json"))
            for row in json.loads(shard.read_bytes())["records"]
            if row["declaration"]["identity"]["key"] == "oteryn:service.trade.baltim"
        )
        wraps = [
            row
            for row in baltim["offers"]
            if row["item"]["key"] == "oteryn:item.tibia.i50293"
        ]
        self.assertEqual(
            [(r.get("count"), r.get("sub_type"), r["unit_price"]) for r in wraps],
            [(1, 500, 434028)],
        )


if __name__ == "__main__":
    unittest.main()
