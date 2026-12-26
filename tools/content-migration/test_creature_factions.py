"""Native creature behavior must retain the complete world faction relationships."""

import json
import unittest
from pathlib import Path

from bind_monster_source_definitions import CREATURES
from creature_reference_corrections import install_native

ROOT = Path(__file__).resolve().parents[2]

# Already present before corrections. Crystal 201189f8, under data-global/monster/.
UPSTREAM = {
    "priestess_of_the_wild_sun",  # humans/priestess_of_the_wild_sun.lua:40-41
    "quara_kindler",  # aquatics/quara_kindler.lua:4-5
    "rootthing_conservator",  # plants/rootthing_conservator.lua:4-5
}


class CreatureFactionsTest(unittest.TestCase):
    def test_native_factions_match_all_world_behaviors(self):
        expected = {
            row["definition"]["identity"]["key"]: profile["faction"]
            for path in (ROOT / "content/behaviors").glob("behaviors-*.json")
            for row in json.loads(path.read_bytes())["records"]
            if "faction" in (profile := row["authoring"]["profile"])
        }
        native = json.loads((ROOT / CREATURES).read_bytes())
        profiles = {
            behavior["target"]["key"]: behavior["data"]["profile"]
            for row in native["records"]
            if (behavior := row.get("behavior"))
        }
        # Recreate the input even after the coordinator regenerates the provider.
        for key in expected:
            if key.rsplit(".", 1)[-1] not in UPSTREAM:
                profiles[key].pop("faction", None)

        install_native(ROOT, native)
        actual = {k: p["faction"] for k, p in profiles.items() if "faction" in p}
        self.assertEqual(expected.keys(), actual.keys())
        for key, faction in expected.items():
            with self.subTest(behavior=key):
                self.assertEqual(faction, actual[key])
