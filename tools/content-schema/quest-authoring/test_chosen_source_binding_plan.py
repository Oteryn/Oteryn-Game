import json
import pathlib
import unittest

from native_talk_binding_evidence import canonical_definitions
from quest_native_binding_preflight import verify_stage_runtime

ROOT = pathlib.Path(__file__).resolve().parents[3]
PLAN = ROOT / "content/quests/missions/completion-binding-plan.json"
SOURCE = (
    ROOT
    / "tools/content-schema/quest-authoring/samples/server-completion/chosen-source-events-rewards/packet.json"
)


REGISTERED_TALK_QUESTS = {
    "oteryn:quest.an_interest_in_botany_quest",
    "oteryn:quest.authored.a_pirate_s_death_to_me",
    "oteryn:quest.goblin_merchant_quest",
    "oteryn:quest.machinery_of_war_quest",
    "oteryn:quest.authored.annual_autumn_vintage",
    "oteryn:quest.authored.demon_wars_world_change",
    "oteryn:quest.barbarian_test",
    "oteryn:quest.bored_mini_world_change",
}

REGISTERED_TALK_STAGES = {(key, "s1") for key in REGISTERED_TALK_QUESTS} | {
    ("oteryn:quest.authored.bank_robbery_mini_world_change", "s1"),
    ("oteryn:quest.authored.child_of_destiny_quest", "s1"),
    ("oteryn:quest.authored.child_of_destiny_quest", "s5"),
    ("oteryn:quest.authored.make_believe_quest", "s1"),
    # q115 train 2 registers native talk for 20 Years a Cook, Make Believe and Shards.
    ("oteryn:quest.authored.20_years_a_cook_quest", "s1"),
    ("oteryn:quest.authored.20_years_a_cook_quest", "s2"),
    ("oteryn:quest.authored.make_believe_quest", "s3"),
    ("oteryn:quest.authored.make_believe_quest", "s5"),
    ("oteryn:quest.authored.shards_of_a_broken_moon_quest", "s1"),
    ("oteryn:quest.authored.shards_of_a_broken_moon_quest", "s2"),
    ("oteryn:quest.authored.shards_of_a_broken_moon_quest", "s5"),
    ("oteryn:quest.shadows_of_yalahar_quest", "s1"),
    ("oteryn:quest.the_shattered_isles_quest", "s1"),
    ("oteryn:quest.the_shattered_isles_quest", "s3"),
    ("oteryn:quest.the_shattered_isles_quest", "s6"),
    ("oteryn:quest.to_blind_the_enemy_quest", "s1"),
    ("oteryn:quest.authored.top_of_the_city_quest", "s1"),
    ("oteryn:quest.authored.top_of_the_city_quest", "s4"),
    # q115 train 5 registers native talk for the Secret Service opening.
    ("oteryn:quest.secret_service_quest", "s1"),
    # Eclesius starts the assistant circuit through a native dialogue callback.
    ("oteryn:quest.the_scatterbrained_sorcerer_quest", "s1"),
} | {("oteryn:quest.pilgrimage_of_ashes", f"s{stage}") for stage in range(1, 8)}



class ChosenSourceBindingPlanTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.plan = json.loads(PLAN.read_text(encoding="utf-8"))
        cls.source = json.loads(SOURCE.read_text(encoding="utf-8"))
        cls.source_keys = {row["quest_ref"]["key"] for row in cls.source["records"]}
        cls.by_quest = {row["quest"]: row for row in cls.plan["records"]}

    def test_population(self):
        self.assertEqual({"quests": 304, "stages": 1883}, self.plan["counts"])
        rotten = self.by_quest["oteryn:quest.rotten_blood_quest"]
        self.assertEqual(4, len(rotten["stages"]))
        self.assertEqual(2, len(rotten["reward_identity_associations"]))
        self.assertEqual(236, len(self.source_keys))
        self.assertTrue(self.source_keys <= set(self.by_quest))
        source_rows = [self.by_quest[key] for key in self.source_keys]
        self.assertEqual(1467, sum(len(row["stages"]) for row in source_rows))
        self.assertEqual(
            510, sum(len(row["reward_identity_associations"]) for row in source_rows)
        )

    def test_source_rows_remain_non_executable(self):
        self.assertFalse(self.plan["runtime_enabled"])
        for key in self.source_keys:
            row = self.by_quest[key]
            self.assertFalse(row["runtime_enabled"])
            self.assertIsNone(row["native_reward_delivery_binding"])
            for stage in row["stages"]:
                if key == "oteryn:quest.adventures_of_galthen_quest" and stage[
                    "stage_key"
                ] in {"s5", "s8"}:
                    self.assertFalse(stage["runtime_enabled"])
                    stage_key = stage["stage_key"]
                    predecessor, creature = {
                        "s5": ("s4", "ahau"),
                        "s8": ("s7", "mitmah_vanguard"),
                    }[stage_key]
                    self.assertEqual(
                        stage["native_dispatch_binding"],
                        {
                            "owner": "native_kills",
                            "creature": {
                                "family": "Creature",
                                "key": "oteryn:creature." + creature,
                                "revision": "definition-r1",
                            },
                            "transition": "oteryn:quest-transition/chosen-source/adventures_of_galthen_quest/"
                            + stage_key,
                            "predecessor": {
                                "track": "oteryn:quest-progress/chosen-source/adventures_of_galthen_quest/"
                                + predecessor,
                                "value": 1,
                            },
                        },
                    )
                elif (key, stage["stage_key"]) in REGISTERED_TALK_STAGES:
                    self.assertTrue(stage["runtime_enabled"])
                    verify_stage_runtime(ROOT, canonical_definitions(ROOT)[key], stage)
                else:
                    self.assertFalse(stage["runtime_enabled"])
                    self.assertIsNone(stage["native_dispatch_binding"])
                self.assertIsNone(stage["selected_NPC_branch"])
                self.assertIsNone(stage["NPC_dialogue_candidates"])

    def test_source_talk_stages_keep_dialogue_hold(self):
        talks = []
        for key in self.source_keys:
            for stage in self.by_quest[key]["stages"]:
                intent = stage["event_identity_associations"]
                if intent["kind"] == "talk":
                    talks.append(intent)
        self.assertEqual(251, len(talks))
        self.assertTrue(
            all("DIALOGUE_LANE_OWNS_TALK_BINDING" in row["unresolved"] for row in talks)
        )

    def test_authored_dialogue_candidates_are_preserved(self):
        authored = [
            row for row in self.plan["records"] if row["quest"] not in self.source_keys
        ]
        self.assertEqual(68, len(authored))
        talks = [
            stage
            for row in authored
            for stage in row["stages"]
            if stage["event_identity_associations"]["kind"] == "talk"
        ]
        self.assertEqual(79, len(talks))
        self.assertTrue(
            all(stage["NPC_dialogue_candidates"] is not None for stage in talks)
        )

    def test_selected_native_kills_and_registered_talk_keep_rewards_held(self):
        bound = {
            (row["quest"], stage["stage_key"])
            for row in self.plan["records"]
            for stage in row["stages"]
            if stage["native_dispatch_binding"] is not None
        }
        self.assertEqual(
            bound,
            {
                ("oteryn:quest.adventures_of_galthen_quest", "s5"),
                ("oteryn:quest.adventures_of_galthen_quest", "s8"),
            }
            | REGISTERED_TALK_STAGES,
        )

    def test_only_registered_native_talk_stage_is_enabled(self):
        bound = [
            (row["quest"], stage)
            for row in self.plan["records"]
            for stage in row["stages"]
            if stage["native_dispatch_binding"] is not None
            and stage["event_identity_associations"]["kind"] == "talk"
        ]
        self.assertEqual(
            REGISTERED_TALK_STAGES, {(key, stage["stage_key"]) for key, stage in bound}
        )
        self.assertEqual(len(REGISTERED_TALK_STAGES), len(bound))
        for quest, stage in bound:
            self.assertTrue(stage["runtime_enabled"])
            self.assertEqual("npc_dialogue", stage["native_dispatch_binding"]["kind"])
            verify_stage_runtime(ROOT, canonical_definitions(ROOT)[quest], stage)
        self.assertEqual(
            0,
            sum(
                row["native_reward_delivery_binding"] is not None
                for row in self.plan["records"]
            ),
        )


if __name__ == "__main__":
    unittest.main()
