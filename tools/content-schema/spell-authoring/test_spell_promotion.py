"""Promotion gates in registered spell data and the native Challenge profile."""

import copy
import json
import unittest
from pathlib import Path

from build_executable_catalog import apply_owner_decisions
from build_native_profiles import register_profile

SAMPLES = Path(__file__).with_name("samples")


class SpellPromotionTests(unittest.TestCase):
    def test_challenge_and_enchant_staff_require_promotion(self):
        catalog = json.loads((SAMPLES / "executable-spell-catalog.json").read_bytes())
        spells = {
            row["bundle"]["spell"]["name"]: row["bundle"]["spell"]
            for row in catalog["bundles"]
        }
        cases = {
            "Challenge": ("knight", "elite_knight"),
            "Enchant Staff": ("sorcerer", "master_sorcerer"),
        }
        # Reproduce the generic S8 expansion even after snapshots are refreshed.
        for name, (base, promoted) in cases.items():
            spells[name]["requirements"]["vocations"] = [promoted, base]
        expected = {name: copy.deepcopy(spells[name]) for name in cases}
        apply_owner_decisions(catalog)
        for name, (_, promoted) in cases.items():
            with self.subTest(spell=name):
                expected[name]["requirements"]["vocations"] = [promoted]
                self.assertEqual(spells[name], expected[name])

        native = json.loads((SAMPLES / "native-spell-profiles.json").read_bytes())
        profile = next(p for p in native["profiles"] if p["name"] == "Challenge")
        profile["spell"]["requirements"]["vocations"] = ["elite_knight", "knight"]
        register_profile(profile)
        self.assertEqual(
            profile["spell"]["requirements"]["vocations"], ["elite_knight"]
        )
