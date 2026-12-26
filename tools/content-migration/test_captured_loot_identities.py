"""Verify stale donor numbers against the client and captured Fandom rolls."""

import json
import unittest
from pathlib import Path

import creature_reference_corrections as corrections

ROOT = Path(__file__).resolve().parents[2]


class CapturedLootIdentitiesTest(unittest.TestCase):
    def test_measured_drops_use_the_client_item_once(self):
        samples = ROOT / "tools/content-schema/monster-authoring/samples"
        capture = json.loads((samples / "wiki-population-2026-09-27.json").read_bytes())
        monsters = {row["monster"]: row for row in capture["monsters"]}
        client = (
            ROOT / "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
        )
        items = [json.loads(line) for line in client.read_text().splitlines()]
        world = ROOT / "content/world/definitions"
        reference = json.loads((world / "reference.json").read_bytes())
        declarations = json.loads((world / "declarations.json").read_bytes())
        corrections.apply(reference, declarations, corrections.load_facts(ROOT))
        records = {row["identity"]["key"]: row for row in reference["records"]}
        for name, item, obsolete in (
            ("emerald_damselfly", "simple jo staff", 50166),
            ("ratmiral_blackwhiskers", "transcendence potion", 51302),
            ("tentugly_s_head", "transcendence potion", 51302),
            ("the_dread_maiden", "transcendence potion", 51302),
        ):
            with self.subTest(creature=name):
                (number,) = (r["id"] for r in items if r["name"] == "a " + item)
                creature = records["oteryn:creature." + name]
                entries = records[creature["loot"]["key"]]["entries"]
                keys = [e["item"]["key"] for e in entries]
                self.assertNotIn(f"oteryn:item.tibia.i{obsolete}", keys)
                self.assertEqual(keys.count(f"oteryn:item.tibia.i{number}"), 1)
                entry = entries[keys.index(f"oteryn:item.tibia.i{number}")]
                (roll,) = (
                    r for r in monsters[name]["loot_chances"] if r["item"] == item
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
