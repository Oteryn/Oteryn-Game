"""Check the authored branches before the coordinator rebuilds the catalogue."""

import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUESTS = ROOT / "content/quests"


class QuestRows(unittest.TestCase):
    def test_blood_well_repeats_preserve_tool_and_progress(self):
        rows = json.loads((QUESTS / "authored-world-callbacks.json").read_bytes())[
            "callbacks"
        ]
        offers = [
            row for row in rows if "/authored-ferumbras-well/offer-" in row["key"]
        ]
        self.assertTrue(offers)
        for offer in offers:
            flag, total = offer["storage"]
            if total["minimum"]:
                continue
            branches = [
                row
                for row in offers
                if row["item_on_target"] == offer["item_on_target"]
            ]
            for count in range(1, total["maximum"] + 2):
                state = {flag["track"]: flag["set"], total["track"]: count}
                refusals = []
                for row in branches:
                    failed = [
                        g["track"]
                        for g in row["storage"]
                        if not g["minimum"] <= state[g["track"]] <= g["maximum"]
                    ]
                    self.assertTrue(failed, row["key"])
                    refusal = row["effects"].get("tool_refusal")
                    if refusal and failed == [refusal["track"]]:
                        refusals.append(refusal["message"])
                item = offer["key"].split("/offer-")[1].replace("-", " ")
                self.assertEqual(
                    refusals, [f"You already put the {item} on the blood well."]
                )

    def test_journeys_are_visible_in_the_log(self):
        for name in ("berserker_treasure", "black_knight", "hidden_threats"):
            (journal,) = json.loads(
                (QUESTS / "journals" / f"r4_{name}.json").read_bytes()
            )["journals"]
            self.assertEqual(journal["kind"], "storyline", name)
            self.assertTrue(journal["missions"])

    def test_feather_sites_have_distinct_discovery_texts(self):
        journey = json.loads(
            (QUESTS / "authored-bindings/threatened_dreams_journey.json").read_bytes()
        )
        messages = [
            stage["trigger"]["callback"]["success_message"]
            for quest in journey["quests"]
            for stage in quest["stages"]
            if stage["key"].startswith("swan-feather-")
        ]
        self.assertTrue(messages)
        self.assertEqual(len(set(messages)), len(messages))

    def test_dead_archer_requires_the_entry_and_the_native_claim(self):
        (binding,) = json.loads(
            (QUESTS / "authored-bindings/qmech-m01c-dead-archer.json").read_bytes()
        )["quests"]
        quest = binding["quest"]
        definition = next(
            record["definition"]
            for shard in (QUESTS / "definitions").glob("quests-*.json")
            for record in json.loads(shard.read_bytes())["records"]
            if record["definition"]["identity"]["key"] == quest
        )
        rule = json.loads(
            (QUESTS / "claim-sets/r4_questp2_dead_archer.json").read_bytes()
        )[quest]
        self.assertTrue(rule["mint_only"])
        (claim,) = definition["claims"]
        self.assertEqual(
            rule["groups"],
            [[claim["key"].removeprefix("oteryn:reward-claim.").replace(".", "/")]],
        )
        for stage in binding["stages"]:
            (gate,) = stage["trigger"]["usage"]["storage"]
            self.assertEqual(rule["required_progress"], {gate["track"]: gate["set"]})

    def test_labyrinth_supplies_finish_in_either_order_without_replay(self):
        rows = json.loads((QUESTS / "world-callbacks/dream-courts.json").read_bytes())[
            "callbacks"
        ]
        supplies = [r for r in rows if r["quest"].endswith(".labyrinth_supplies")]

        def eligible(row):
            return all(
                g["minimum"] <= state.get(g["track"], -1) <= g["maximum"]
                for g in row["storage"]
            )

        starts = [row for row in supplies if not row.get("completes")]
        self.assertEqual(len(starts), 2)
        for first, second in (starts, starts[::-1]):
            state = {}
            for index, site in enumerate((first, second)):
                choices = [
                    r
                    for r in supplies
                    if r["selector"] == site["selector"] and eligible(r)
                ]
                self.assertEqual(len(choices), 1)
                row = choices[0]
                self.assertEqual(row.get("completes", False), index == 1)
                self.assertEqual(
                    row["effects"]["item_reward"], site["effects"]["item_reward"]
                )
                state.update(
                    {
                        g["track"]: g["set"]
                        for g in row["storage"]
                        if not g.get("preserve")
                    }
                )
            self.assertFalse(any(eligible(r) for r in supplies))
