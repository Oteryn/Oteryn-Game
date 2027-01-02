import json
import unittest
from pathlib import Path

import import_cyclopedia_global as cyclopedia

ROOT = Path(__file__).resolve().parents[2]


class MortalMaceTest(unittest.TestCase):
    def test_client_admission_removes_club_modifier(self):
        reference = json.loads(
            (ROOT / "content/world/definitions/reference.json").read_bytes()
        )
        mace = next(
            row
            for row in reference["records"]
            if row["identity"]["key"] == "oteryn:item.tibia.i31580"
        )
        cyclopedia.apply_admissions([mace], ROOT)
        modifiers = mace["semantics"]["skill_modifiers"]["value"]["modifiers"]
        self.assertEqual(modifiers, {"state": "KNOWN", "value": []})
