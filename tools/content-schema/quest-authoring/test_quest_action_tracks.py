"""Crystal 201189f8 action bounds and the Emperor dialogue handouts."""

import copy
import json
import unittest

import quests_2_emperor_state as authoring


class ActionTracks(unittest.TestCase):
    def setUp(self):
        root = authoring.ROOT / "content/quests"
        self.quests = json.loads((root / "missions/quest-state.json").read_bytes())[
            "quests"
        ]
        self.tracks = {t["key"]: t for q in self.quests for t in q["tracks"]}

    def test_barrel_writes_and_pumpkin_cooldown_survive_repeated_lowering(self):
        self.quests = [q for q in self.quests if q["quest"] != authoring.PUMPKIN]
        for key in authoring.BARRELS:
            self.tracks[key].update(max=0, bounds_basis="observed_values")
        authoring.append_tracks(self.quests)
        before = copy.deepcopy(self.quests)
        authoring.append_tracks(self.quests)
        self.assertEqual(self.quests, before)
        for key in authoring.BARRELS:
            self.assertEqual(self.tracks[key]["max"], 1)
        (pumpkin,) = [q for q in self.quests if q["quest"] == authoring.PUMPKIN]
        (skinned,) = pumpkin["tracks"]
        self.assertEqual(
            skinned["key"],
            "oteryn:quest-progress/quest/u8_2/the_mutated_pumpkin/skinned",
        )
        self.assertEqual(
            (skinned["initial"], skinned["min"], skinned["max"]), (0, 0, 2**63 - 1)
        )
        self.assertEqual(pumpkin["transitions"], [])

    def test_conflicting_bound_is_rejected_before_mutation(self):
        self.tracks[min(authoring.BARRELS)]["max"] += 1
        before = copy.deepcopy(self.quests)
        with self.assertRaisesRegex(ValueError, "BARREL_BOUNDS"):
            authoring.append_tracks(self.quests)
        self.assertEqual(self.quests, before)

    def test_emperor_handouts_leave_their_own_questline_gate(self):
        path = authoring.ROOT / "content/quests/npc-callbacks/wrath-city.json"
        callbacks = json.loads(path.read_bytes())["callbacks"]
        # zalamon.lua:392-400, a_sleeping_dragon.lua:210-222, zizzle.lua:75-92.
        for npc, item, stage, mission, value in (
            ("zalamon", 11364, 6, "mission03", 1),
            ("a_sleeping_dragon", 10343, 28, "mission10", 1),
            ("zizzle", 11362, 29, "mission10", 2),
        ):
            (callback,) = [
                c
                for c in callbacks
                if (c["give"] or {}).get("item") == f"oteryn:item.tibia.i{item}"
            ]
            self.assertEqual(callback["npc"], f"oteryn:npc.{npc}")
            self.assertEqual(callback["give"]["count"], 1)
            for change in callback["storage"]:
                track = self.tracks[change["track"]]
                self.assertEqual(track["quest"], callback["quest"])
                self.assertLessEqual(track["min"], change["set"])
                self.assertLessEqual(change["set"], track["max"])
            steps = {s["track"].split("/")[-1]: s for s in callback["storage"]}
            gate = steps["questline"]
            self.assertEqual(
                (gate["minimum"], gate["maximum"], gate["set"]),
                (stage, stage, stage + 1),
            )
            self.assertEqual(steps[mission]["set"], value)
            if npc == "zizzle":
                self.assertEqual(steps["boss_status"]["set"], 1)
                self.assertEqual(steps["inner_sanctum"]["set"], 1)
