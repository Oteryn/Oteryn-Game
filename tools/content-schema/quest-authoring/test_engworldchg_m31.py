"""Selected world-change journeys must have executable, source-bound personal stages."""
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[3]
PROFILE = ROOT / "content/quests/world-change-journals.json"
KEYS = {
    "down_the_drain",
    "fire_from_the_earth", "fury_gates", "grimvale", "hive_born", "hive_outpost",
    "horse_station", "insectoid_invasion", "jungle_camp", "kingsday", "lumberjack", "noodles_is_gone",
}


class NativeWorldChangeJournals(unittest.TestCase):
    def test_fury_has_a_safe_admitted_return_and_completion_egress(self):
        program = next(p for p in json.loads(PROFILE.read_text())["programs"] if p["key"] == "fury_gates")
        callbacks = {c["key"].rsplit("/", 1)[-1]: c for c in program["world_callbacks"]}
        entry, seal, egress = (callbacks[k] for k in ("entry", "seal", "egress"))
        self.assertEqual(program["egress_callbacks"], [egress["key"]])
        self.assertEqual(seal["teleport"], entry["selector"]["position"])
        self.assertEqual(egress["teleport"], entry["selector"]["position"])
        self.assertEqual(egress["selector"]["position"], entry["teleport"])
        self.assertIsNone(egress["minimum_level"])
        self.assertEqual(egress["storage"], [{"track":program["phase_track"],"minimum":1,"maximum":7,"set":1,"at_least":True}])

    def test_fire_has_a_native_fifty_kill_goal_and_achievement(self):
        program = next(p for p in json.loads(PROFILE.read_text())["programs"]
                       if p["key"] == "fire_from_the_earth")
        self.assertTrue(program["runtime_enabled"])
        self.assertEqual(program["achievement"], "oteryn:achievement/fire_from_the_earth")
        self.assertEqual(program["completion"]["counter_target"], 50)
        entry, = program["world_callbacks"]
        cohort = entry["effects"]["encounter"]
        self.assertEqual(len(cohort["monsters"]), 7)
        self.assertEqual({m["creature"] for m in cohort["monsters"]},
                         {c["creature"] for c in program["counters"]})
        self.assertEqual(cohort["players"][0]["from"], {"x":32037,"y":32588,"floor":-7})
        self.assertTrue(any(s["track"].endswith("/kills") and s["maximum"] == 49
                            and s.get("preserve") for s in entry["storage"]))

    def test_every_selected_recipe_has_exact_stage_bindings(self):
        document = json.loads(PROFILE.read_text())
        self.assertEqual(document["schema"], 1)
        self.assertEqual({p["key"] for p in document["programs"]}, KEYS)
        definitions = {}
        for path in (ROOT / "content/quests/definitions").glob("quests-*.json"):
            for row in json.loads(path.read_text())["records"]:
                definition = row["definition"]
                definitions[definition["identity"]["key"]] = definition
        for program in document["programs"]:
            with self.subTest(program=program["key"]):
                definition = definitions[program["quest"]]
                recipe = definition.get("recipe") or definition["oteryn_recipe"]["payload"]["recipe"]
                stages = recipe.get("stages", recipe.get("steps"))
                self.assertEqual(set(program["stage_bindings"]), {s["key"] for s in stages})
                self.assertEqual(program["requires_premium"], recipe["requirements"]["premium"])
                self.assertEqual(program["minimum_level"], recipe["requirements"]["min_level"])
                for callback in program["world_callbacks"]:
                    self.assertEqual(callback.get("minimum_level", 0), None if callback["key"] in program.get("egress_callbacks", []) else recipe["requirements"]["min_level"])
                self.assertEqual(program["repeat"], "once")
                self.assertEqual(program["mode"], "reset_bound" if "reset_gate" in program else "shared_escort" if program["key"] == "noodles_is_gone" else "personal_on_demand")
