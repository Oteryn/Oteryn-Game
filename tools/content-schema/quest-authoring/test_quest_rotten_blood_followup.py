"""The non-runtime projection must not promise an item or prescribe a boss order."""
import json
import unittest
from pathlib import Path

from quest_completion_authoring import validate_journey


class RottenBloodRecipe(unittest.TestCase):
    def test_any_order_and_first_victory_rewards(self):
        shard = Path(__file__).resolve().parents[3] / "content/quests/definitions/quests-00100-00199.json"
        chosen, = (r["definition"]["oteryn_recipe"] for r in json.loads(shard.read_text())["records"]
                   if r["definition"]["identity"]["key"] == "oteryn:quest.rotten_blood_quest")
        self.assertFalse(chosen["runtime_enabled"])
        payload = chosen["payload"]
        recipe = payload["recipe"]
        validate_journey(recipe)
        self.assertEqual(payload["title_stage_keys"][recipe["wiki_title"]],
                         [stage["key"] for stage in recipe["stages"]])
        children = {"Chagorz", "Ichgahal", "Murcion", "Vemiath"}
        stages = [s for s in recipe["stages"] if children.intersection(s["targets"])]
        self.assertEqual(len(stages), 1)
        self.assertEqual(set(stages[0]["targets"]), children)
        self.assertEqual(stages[0]["count"], 4)
        self.assertEqual({r["kind"]: r["name"] for r in recipe["reward_intents"]},
                         {"outfit": "Decaying Defender", "access": "Crimson Offering"})
        self.assertIn("Bag You Covet", " ".join(recipe["adaptations"]))
