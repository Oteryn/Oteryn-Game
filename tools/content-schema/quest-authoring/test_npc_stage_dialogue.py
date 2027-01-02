"""Check the authored dialogue gates against the adjacent quest stages."""

import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUESTS = ROOT / "content/quests"


def read(path):
    return json.loads((QUESTS / path).read_bytes())


def admits(row, **tracks):
    return all(
        gate["minimum"] <= tracks[gate["track"].split("/")[-1]] <= gate["maximum"]
        for field in ("storage", "requires")
        for gate in row.get(field, [])
    )


class NpcStageDialogue(unittest.TestCase):
    def test_smaralda_requires_the_bag_before_boarding(self):
        pirate = read("authored-bindings/m01a-a-pirates-death-to-me.json")["quests"][0]
        joins = []
        for stage in pirate["stages"]:
            trigger = stage["trigger"]
            for row in [trigger.get("callback", {}), *trigger.get("alternatives", [])]:
                if "join" in row.get("keywords", []):
                    joins.append(row)
        self.assertEqual(len(joins), 2)
        for bag, captures, topics in [
            (0, 0, [1]),
            (1, 4, []),
            (1, 5, [0]),
            (0, 5, [1]),
        ]:
            self.assertEqual(
                [
                    r["next_topic"]
                    for r in joins
                    if admits(r, s1=1, bag=bag, captures=captures, voyage=0)
                ],
                topics,
            )

    def test_bewitched_daily_restart_cannot_pay_or_erase_pending_defence(self):
        (quest,) = read("authored-bindings/bewitched-journey.json")["quests"]
        callbacks = {s["key"]: s["trigger"].get("callback") for s in quest["stages"]}
        finish = callbacks["s6"]
        restart = callbacks["daily-restart"]
        self.assertEqual(restart["selector"], finish["selector"])
        self.assertNotIn("experience", restart)
        self.assertFalse(
            next(s for s in quest["stages"] if s["key"] == "daily-restart")["completes"]
        )
        for row, stage in [(finish, 2), (restart, 3)]:
            gate = row["activation"]
            self.assertEqual((gate["minimum"], gate["maximum"]), (stage, stage))
            self.assertEqual(gate["track"], row["storage"][0]["track"])
            for defense in range(4):
                self.assertEqual(
                    admits(row, defense=defense, **{"bane-bringer": 1}),
                    defense == stage,
                )
        self.assertEqual(
            {s["track"].split("/")[-1]: s["set"] for s in restart["storage"]},
            {"defense": 0, "bane-bringer": 0},
        )
        (stamp,) = finish["state_ops"]
        (check,) = restart["state_ops"]
        self.assertEqual(stamp["effect"], {"kind": "set_now"})
        self.assertEqual(stamp["track"], check["track"])
        self.assertNotEqual(
            stamp["track"], callbacks["s5-encounter"]["state_ops"][0]["track"]
        )
        self.assertEqual(check["from"], {"kind": "elapsed_at_least", "seconds": 86400})

    def test_brothers_explain_repairs_until_permission_or_investigation(self):
        replies = read("../dialogues/quests/dark-trails.json")["replies"]
        for name in ("elliott", "jacob"):
            row = next(
                r
                for r in read("npc-offers/r4_dark_trails.json")["offers"]
                if r["npc"] == "oteryn:npc." + name
            )
            self.assertEqual(row["keywords"], ["abandoned sewers"])
            self.assertEqual(row["reply"], replies[f"source-only:{name}:62"]["lines"])
            for mission in (-1, 0, 21, 22):
                self.assertEqual(
                    admits(row, mission05=-1, mission=mission), mission < 22
                )
                self.assertFalse(admits(row, mission05=1, mission=mission))

    def test_ezebeth_repeat_is_read_only(self):
        row = next(
            r
            for r in read("npc-offers/r4_dark_trails.json")["offers"]
            if r["npc"] == "oteryn:npc.ezebeth"
        )
        self.assertEqual(row["keywords"], ["outfit"])
        self.assertEqual(row["reply"], ["You already have the outfit."])
        self.assertNotIn("transition", row)
        self.assertFalse(admits(row, outfit=0))
        self.assertTrue(admits(row, outfit=1))

    def test_bat_repeats_without_starting_the_quest_again(self):
        (row,) = [
            offer
            for offer in read("npc-offers/r4_bloody_tusks.json")["offers"]
            if offer["npc"] == "oteryn:npc.an_ominous_bat"
        ]
        self.assertEqual(row["keywords"], ["hi", "hello", "hail"])
        self.assertEqual(row["reply"], ["<the bat just glares at you>"])
        self.assertFalse(admits(row, questline=0))
        self.assertTrue(admits(row, questline=1))
        self.assertNotIn("transition", row)

    def test_repair_report_requires_the_commission_and_every_repair(self):
        reward = next(
            r
            for r in read("npc-callbacks/too-hot-to-handle.json")["callbacks"]
            if r["key"].endswith("/too-hot-repair-report")
        )
        self.assertEqual(reward["keywords"], ["hi"])
        (offer,) = read("npc-offers/r4_too_hot_to_handle.json")["offers"]
        self.assertEqual(offer["keywords"], ["report"])
        self.assertEqual(offer["npc"], reward["npc"])
        self.assertEqual(offer["transition"], reward["key"])
        self.assertEqual(offer["reply"], reward["reply"])
        self.assertEqual(offer["requires"], reward["requires"])
        ready = {g["track"].split("/")[-1]: g["minimum"] for g in reward["requires"]}
        for stage in range(4):
            self.assertEqual(admits(offer, stage=stage, **ready), stage == 2)
        for track, count in ready.items():
            self.assertFalse(admits(offer, stage=2, **{**ready, track: count - 1}))

    def test_mail_quotes_and_lootmonger_exception(self):
        capture = (
            ROOT / "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
        )
        with capture.open() as rows:
            items = {
                item["id"]: item
                for item in map(json.loads, rows)
                if item["id"] in {3503, 3505, 44602}
            }
        for item, prices in [(3503, {10, 15}), (3505, {5, 8})]:
            self.assertEqual(
                {
                    o["price"]
                    for o in items[item]["npc_buy_from"]
                    if o["npc"] == "Rock in a Hard Place"
                },
                prices,
            )
        buyers = items[44602]["npc_sell_to"]
        self.assertNotIn("The Lootmonger", {o["npc"] for o in buyers})
        self.assertIn(2500, {o["price"] for o in buyers})
        shop = next(
            r["declaration"]
            for f in (ROOT / "content/services/trade").glob("trade-*.json")
            for r in json.loads(f.read_bytes())["records"]
            if r["declaration"]["identity"]["key"]
            == "oteryn:service.trade.the_lootmonger"
        )
        self.assertEqual(
            [
                (o["direction"], o["unit_price"])
                for o in shop["offers"]
                if o["item"]["key"].endswith(".i44602")
            ],
            [("BuyFromPlayer", 1000)],
        )

    def test_journey_evidence_names_mounted_tests(self):
        tests = ROOT / "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests"
        evidence = (
            Path(__file__)
            .with_name("quest-journey-evidence.tsv")
            .read_text()
            .splitlines()
        )
        for key in ("edron_goblin_quest", "life_ring_quest"):
            (row,) = (
                line.split("\t") for line in evidence if line.startswith(key + "\t")
            )
            self.assertEqual(row[1], "Journey")
            module, name = row[2].split("::")
            self.assertIn(
                f"#[test]\nfn {name}(", (tests / (module + ".rs")).read_text()
            )
