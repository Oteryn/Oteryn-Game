"""BL-scarlett acceptance and Crystal 201189f Ferumbras element routes."""

import json
import unittest
from pathlib import Path

from questpc7_grave_programme import build

ROOT = Path(__file__).resolve().parents[3]


class EncounterRules(unittest.TestCase):
    def test_scarlett_timers(self):
        rows, _ = build(ROOT)
        lever = next(row for row in rows if row["key"].endswith("-scarlett-lever"))
        phase = lever["effects"]["encounter"]["phase"]["grave_danger"]
        fight = phase["fight"]["scarlett_etzel"]
        self.assertEqual(fight["lock_ms"], 4000)
        self.assertEqual(fight["armor_cooldown_ms"], 20000)

    def test_gem_order_and_wrong_lever_reset(self):
        path = ROOT / "content/quests/authored-world-callbacks.json"
        rows = {
            row["key"].split("/")[-1]: row
            for row in json.loads(path.read_bytes())["callbacks"]
            if "/authored-ferumbras-elements/" in row["key"]
        }
        # movements_{red,green}_gem.lua:54-61, movements_blue_gem.lua:53-60
        red, blue, green = (33651, 32661), (33671, 32638), (33613, 32691)
        routes = {
            "red": [red, blue, green, (33671, 32688)],
            "blue": [blue, green, red, (33672, 32688)],
            "green": [green, blue, red, (33673, 32688)],
        }

        def pull(position, stage):
            matches = []
            for key, row in rows.items():
                if not key.startswith("lever-"):
                    continue
                guard = row["storage"][0]
                tile = row["selector"]["native"]["position"]
                if tile == {"x": position[0], "y": position[1], "floor": -13} and (
                    guard["minimum"] <= stage <= guard["maximum"]
                ):
                    matches.append(row)
            self.assertEqual(len(matches), 1, (position, stage))
            return matches[0]

        active = {"kind": "elapsed_less_than", "seconds": 3600}
        for color, route in routes.items():
            stage = rows["gem-" + color]["storage"][0]["set"]
            stages = [stage]
            for index, position in enumerate(route):
                for premature in route[index + 1 :]:
                    # actions_lever_{second,third,four}.lua:7-18
                    wrong = pull(premature, stage)
                    self.assertEqual(wrong["storage"][0]["set"], 0)
                    clock = wrong["state_ops"][0]
                    self.assertEqual(clock["from"], active)
                    self.assertEqual(clock["effect"]["kind"], "add_at_least")
                    self.assertLess(clock["effect"]["value"], 0)
                    self.assertEqual(clock["effect"]["minimum"], 0)
                    self.assertIsNone(wrong.get("lever"))
                    self.assertEqual(wrong["effects"]["requires_form"], 9110)
                    self.assertEqual(
                        wrong["effects"]["eject_players"]["destination"],
                        {"x": 33646, "y": 32654, "floor": -14},
                    )
                lever = pull(position, stage)
                self.assertEqual(lever["state_ops"][0]["from"], active)
                stage = lever["storage"][0]["set"]
                self.assertNotEqual(stage, 0)
                stages.append(stage)
            self.assertEqual(pull(route[0], stage)["storage"][0]["set"], 0)
            # actions_lever_second.lua:20-22, third:29-31 and four:19-21
            for step in range(1, len(route)):
                repeated = pull(route[step], stage)
                self.assertEqual(repeated["storage"][0]["set"], stages[step + 1])
            seal = rows["seal-" + color]["storage"][0]
            self.assertEqual((seal["minimum"], seal["maximum"]), (stage, stage))
