"""Check the shipped native reward closure for both daily seasonal raids."""
import hashlib
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
PREFIX = "oteryn:item.tibia.i"


class SeasonalRaidLootTest(unittest.TestCase):
    def test_native_rewards_admit_the_seasonal_drops_and_corpses(self):
        manifest = json.loads((ROOT / "content/spells.manifest.json").read_bytes())
        loot = manifest["loot_tables"]
        raw = (ROOT / "content" / loot["path"]).read_bytes()
        self.assertEqual(hashlib.sha256(raw).hexdigest(), loot["sha256"])
        document = json.loads(raw)
        tables = {row["identity"]["key"]: row for row in document["tables"]}
        facts = {row["item"]["key"]: row for row in document["items"]}
        provider = json.loads((ROOT / "content" / manifest["creature_profiles"]["path"]).read_bytes())
        creatures = {row["profile"]["target"]["key"]: row["profile"]["data"]["profile"]
                     for row in provider["records"]}
        for name, corpse, capacity, rewards in (
            ("grynch_clan_goblin", 6002, 10, {6496: 301676}),
            ("undead_jester", 18241, 25, {
                # TibiaWiki Loot Statistics:Undead Jester (2732 kills), installed by
                # creature_reference_corrections; canonical rows precede the donor ones.
                3578: 560831, 3081: 5857, 8779: 3660, 8780: 9517,
                8781: 37701, 8782: 37701, 8783: 37701, 8784: 37701, 8853: 396779,
            }),
        ):
            with self.subTest(name=name):
                creature = f"oteryn:creature.{name}"
                binding, = [row for row in document["creature_loot"]
                            if row["creature"]["key"] == creature]
                table = tables[binding["loot"]["key"]]
                entries = {row["item"]["key"]: row for row in table["entries"]}
                for item, probability in rewards.items():
                    key = PREFIX + str(item)
                    self.assertIn(key, entries)
                    self.assertEqual(entries[key]["probability_ppm"], probability)
                    if name == "undead_jester" and item not in (3578, 3081):
                        self.assertEqual((entries[key]["min_count"], entries[key]["max_count"]), (1, 1))
                    self.assertTrue(facts[key]["materializable"])
                key = PREFIX + str(corpse)
                profile = creatures[creature]
                self.assertGreater(profile["experience"], 0)
                self.assertEqual(profile["details"]["corpse_item"]["key"], key)
                self.assertTrue(facts[key]["materializable"])
                self.assertEqual(facts[key]["container_capacity"], capacity)

        provider = json.loads((ROOT / "content" / manifest["item_profiles"]["path"]).read_bytes())
        profiles = {row["production_definition"]["production_key"]: row
                    for row in provider["records"]}
        for item, duration, target in (
            (18241, 10000, 18238), (18238, 300000, 18239),
            (18239, 300000, 18240), (18240, 60000, None),
        ):
            with self.subTest(stage=item):
                profile = profiles[PREFIX + str(item)]
                self.assertEqual(profile["admission"]["legal_destinations"], ["Ground"])
                temporal = profile["semantics"]["temporal"]["value"]
                self.assertEqual(temporal["duration"]["value"], duration)
                self.assertEqual(
                    temporal["decay_target"].get("value", {}).get("key"),
                    PREFIX + str(target) if target is not None else None,
                )
