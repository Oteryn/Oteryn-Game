"""Spawn invariants and W4 donor regressions."""

import json
import unittest
from pathlib import Path

CONTENT = Path(__file__).resolve().parents[2] / "content"


def records(pattern):
    for path in CONTENT.glob(pattern):
        yield from json.loads(path.read_bytes())["records"]


def native_details():
    # The native profile overlay replaces the creature profile it targets, its
    # corpse included (for example i39344, i48397 and i48402).
    path = CONTENT / "creatures/definitions/spell-native-profiles.json"
    return {
        r["profile"]["target"]["key"]: r["profile"]["data"]["profile"]["details"]
        for r in json.loads(path.read_bytes())["records"]
        if r.get("profile")
    }


class W4(unittest.TestCase):
    def test_spawned_creatures(self):
        creatures = {
            r["definition"]["identity"]["key"]: r
            for r in records("creatures/definitions/creatures-*.json")
        }
        tables = {
            r["definition"]["identity"]["key"]: r["definition"]["entries"]
            for r in records("loot/loot-*.json")
        }
        overlays = native_details()

        def details(key):
            return overlays.get(
                key, creatures[key]["authoring"]["profile"]["details"]
            )

        spawned = {
            p["creature"]
            for r in records("world/spawns/spawns-*.json")
            for p in r["declaration"]["points"]
        }
        self.assertTrue(spawned)
        for key in sorted(spawned):
            with self.subTest(key=key):
                row = creatures[key]
                if row["definition"]["loot"] is None:
                    continue
                entries = tables[row["definition"]["loot"]["key"]]
                # Canary quests/the_secret_library/neutral_deepling_warrior.lua:62
                if key == "oteryn:creature.neutral_deepling_warrior":
                    self.assertEqual(entries, [])
                    continue
                corpse = details(key).get("corpse_item")
                if key == "oteryn:creature.poor_soul":
                    # Crystal's corpse 33891 is plain mortal essence with no loot.
                    self.assertEqual(entries, [])
                    self.assertEqual(corpse["key"], "oteryn:item.tibia.i33891")
                    continue
                self.assertTrue(entries)
                # W4 section 1. Both Lua files explicitly set corpse = 0 at line 19.
                zero_corpse = {
                    "oteryn:creature.lost_gnome": [
                        (3031, 2, 100000),
                        (23986, 2, 100000),
                    ],
                    "oteryn:creature.grove_guardian": [
                        (3597, 1, 200000),
                        (3728, 1, 200000),
                        (10300, 1, 300000),
                    ],
                }
                if key in zero_corpse:
                    self.assertIsNone(corpse)
                    self.assertEqual(
                        sorted(
                            (
                                int(e["item"]["key"].split(".i")[-1]),
                                e["max_count"],
                                e["probability_ppm"],
                            )
                            for e in entries
                        ),
                        zero_corpse[key],
                    )
                    self.assertTrue(all(e["min_count"] == 1 for e in entries))
                elif key == "oteryn:creature.michael_the_stalwart":
                    # Crystal marks 44832 unconfirmed and has no matching item.
                    self.assertIsNone(corpse)
                else:
                    self.assertTrue(corpse)
        self.assertIsNone(details("oteryn:creature.michael_the_stalwart").get("corpse_item"))
        for name, item in dict(
            angry_sugar_fairy=48340,
            rootthing_amber_shaper=48402,
            rootthing_nutshell=48397,
        ).items():
            with self.subTest(name=name):
                self.assertEqual(
                    details("oteryn:creature." + name).get("corpse_item", {}).get("key"),
                    f"oteryn:item.tibia.i{item}",
                )
        for name, xp in dict(
            frozen_minion=230,
            thorn_minion=0,
            dragon_wrath=4600,
            glooth_powered_minotaur=2600,
            hateful_soul=5580,
        ).items():
            with self.subTest(name=name):
                self.assertEqual(
                    creatures["oteryn:creature." + name]["authoring"]["profile"][
                        "experience"
                    ],
                    xp,
                )
