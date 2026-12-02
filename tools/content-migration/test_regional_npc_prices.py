"""Quest shop gates follow their authored NPC turn-ins."""
import json
import unittest

from regional_npc_prices import QUEST_TRADE_DATA, QUEST_TRADE_SOURCE, ROOT


class QuestShopTests(unittest.TestCase):
    def test_domizian_offers_open_after_pardon_and_stay_open(self):
        def read(path):
            return json.loads((ROOT / path).read_bytes())

        npc = "oteryn:npc.domizian"
        programme = "oteryn:quest-progress/questpc7/grimvale/programme"
        (source,) = (row for row in read(QUEST_TRADE_SOURCE)["shops"] if row["npc"] == npc)
        (shop,) = (row for row in read(QUEST_TRADE_DATA)["shops"] if row["npc"] == npc)
        (pardon,) = (
            row for row in read("content/quests/npc-callbacks/questpc7-programmes.json")["callbacks"]
            if row["npc"] == npc and "pardon" in row["keywords"]
        )
        (turn_in,) = (row for row in pardon["storage"] if row["track"] == programme)
        (ritual,) = (
            row for row in read("content/quests/questpc7-world-callbacks.json")["callbacks"]
            if row["key"] == "oteryn:quest-callback/questpc7-grimvale-ritual"
        )
        (completion,) = (row for row in ritual["storage"] if row["track"] == programme)
        self.assertEqual(len(shop["offers"]), len(source["offers"]))
        for offer in shop["offers"]:
            with self.subTest(item=offer["item"]["key"]):
                (gate,) = offer["requirements"]
                self.assertEqual((gate["quest"], gate["track"]), (pardon["quest"], programme))
                eligible = range(gate["minimum"], gate["maximum"] + 1)
                self.assertNotIn(gate["initial"], eligible)
                self.assertNotIn(turn_in["maximum"], eligible)
                self.assertIn(turn_in["set"], eligible)
                self.assertIn(completion["minimum"], eligible)
                self.assertIn(completion["set"], eligible)
