"""Check the physical chest to arena entitlement crosswalk against the claims."""

import json
import unittest

import quest_chest_bindings as chests


class ArenaChestSelectors(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        document = json.loads(
            (
                chests.ROOT / "content/quests/authoring/svargrond-arena-chests.json"
            ).read_bytes()
        )
        cls.groups = document["groups"]

    def test_grade_entitlements_for_successive_chest_uses(self):
        # Exercise the authored grouping against a per-character entitlement ledger.
        rank_by_uid = {
            chest["unique_id"]: group["rank"]
            for group in self.groups
            for chest in group["chests"]
        }
        taken = set()

        def take(character, chest):
            receipt = (character, rank_by_uid[chest["unique_id"]])
            if receipt in taken:
                return False
            taken.add(receipt)
            return True

        first, second, third = self.groups
        self.assertTrue(take("one", first["chests"][0]))
        for alternative in first["chests"][1:]:
            self.assertFalse(take("one", alternative))
        self.assertTrue(take("one", second["chests"][1]))
        self.assertTrue(take("one", third["chests"][2]))
        self.assertTrue(take("two", first["chests"][1]))

    def test_every_prize_maps_to_one_exclusive_grade(self):
        definitions = chests.claim_definitions(chests.ROOT)
        placements = {
            (key, uid["unique_id"])
            for key, definition in definitions.items()
            if ".barbarian_arena.reward_" in key
            for placement in definition["placements"]
            for uid in placement["source_binding"]["legacy_unique_ids"]
            if uid["server"] == "crystalserver"
        }
        mapped = set()
        ranks = set()
        for group in self.groups:
            grade = group["grade"]
            rank = group["rank"]
            self.assertEqual(
                rank, ("greenhorn", "scrapper", "warlord").index(grade) + 1
            )
            self.assertNotIn(rank, ranks)
            ranks.add(rank)
            selectors = {}
            for chest in group["chests"]:
                key = chest["claim"]
                category = chest["category"]
                self.assertTrue(
                    key.endswith(
                        f"reward_{grade}_{('present', 'bp', 'weapons')[category - 1]}"
                    )
                )
                selector = (category, chest["choice"])
                self.assertNotIn(selector, selectors)
                selectors[selector] = chest["unique_id"]
                mapped.add((key, chest["unique_id"]))
            self.assertEqual(set(selectors), {(1, 1), (2, 1), (3, 1), (3, 2), (3, 3)})
            self.assertEqual(
                sorted(selectors.values()),
                [selectors[s] for s in sorted(selectors)],
            )
        self.assertEqual(mapped, placements)
