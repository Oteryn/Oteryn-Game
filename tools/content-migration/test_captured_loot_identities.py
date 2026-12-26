"""Verify stale donor numbers against the client and captured Fandom rolls."""

import json
import unittest
from pathlib import Path

import creature_reference_corrections as corrections

ROOT = Path(__file__).resolve().parents[2]


class CapturedLootIdentitiesTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        samples = ROOT / "tools/content-schema/monster-authoring/samples"
        capture = json.loads((samples / "wiki-population-2026-09-27.json").read_bytes())
        cls.monsters = {row["monster"]: row for row in capture["monsters"]}
        client = (
            ROOT / "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
        )
        cls.items = [json.loads(line) for line in client.read_text().splitlines()]
        world = ROOT / "content/world/definitions"
        reference = json.loads((world / "reference.json").read_bytes())
        declarations = json.loads((world / "declarations.json").read_bytes())
        corrections.apply(reference, declarations, corrections.load_facts(ROOT))
        cls.records = {row["identity"]["key"]: row for row in reference["records"]}

    def entries(self, name):
        creature = self.records["oteryn:creature." + name]
        return self.records[creature["loot"]["key"]]["entries"]

    def item_key(self, item):
        (number,) = (r["id"] for r in self.items if r["name"] == "a " + item)
        return f"oteryn:item.tibia.i{number}"

    def test_measured_drops_use_the_client_item_once(self):
        for name, item, obsolete in (
            ("emerald_damselfly", "simple jo staff", 50166),
            ("ratmiral_blackwhiskers", "transcendence potion", 51302),
            ("tentugly_s_head", "transcendence potion", 51302),
            ("the_dread_maiden", "transcendence potion", 51302),
        ):
            with self.subTest(creature=name):
                key = self.item_key(item)
                entries = self.entries(name)
                keys = [e["item"]["key"] for e in entries]
                self.assertNotIn(f"oteryn:item.tibia.i{obsolete}", keys)
                self.assertEqual(keys.count(key), 1)
                entry = entries[keys.index(key)]
                (roll,) = (
                    r for r in self.monsters[name]["loot_chances"] if r["item"] == item
                )
                # The source rate stays in force below ten observations.
                if roll["confidence"] == "estimate":
                    ppm = round(roll["times"] * 1_000_000 / roll["kills"])
                else:
                    ppm = round(roll["canary_percent"] * 10_000)
                self.assertEqual(entry["probability_ppm"], ppm)
                amount = (
                    roll["wiki_amount"]
                    if roll["confidence"] == "estimate"
                    else roll["canary_amount"]
                )
                bounds = list(map(int, amount.split("-")))
                self.assertEqual(
                    (entry["min_count"], entry["max_count"]), (bounds[0], bounds[-1])
                )

    def test_reviewed_rates_match_the_captured_kills(self):
        for name, item in (
            ("draken_elite", "cobra crown"),
            ("sugar_daddy", "biscuit barrier"),
            ("sugar_daddy", "brigadeiro"),
            ("sugar_daddy", "candy-coated quiver"),
            ("sugar_daddy", "cocoa grimoire"),
            ("sugar_daddy", "peppermint backpack"),
        ):
            with self.subTest(creature=name, item=item):
                key = self.item_key(item)
                (roll,) = (
                    r for r in self.monsters[name]["loot_chances"] if r["item"] == item
                )
                self.assertEqual(
                    [
                        e["probability_ppm"]
                        for e in self.entries(name)
                        if e["item"]["key"] == key
                    ],
                    [round(roll["times"] * 1_000_000 / roll["kills"])],
                )

    def test_sugar_daddy_keeps_only_the_original_ring_roll(self):
        item = "ring of temptation"
        key = self.item_key(item)
        rolls = self.monsters["sugar_daddy"]["loot_chances"]
        original = next(r for r in rolls if r["item"] == item)
        self.assertEqual(
            [
                e["probability_ppm"]
                for e in self.entries("sugar_daddy")
                if e["item"]["key"] == key
            ],
            [round(original["canary_percent"] * 10_000)],
        )

    def test_sandking_preserves_the_reviewed_exclusion(self):
        self.assertNotIn(
            "oteryn:item.tibia.i5809",
            [e["item"]["key"] for e in self.entries("the_sandking")],
        )
