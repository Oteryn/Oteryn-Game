import copy
import json
import unittest
from pathlib import Path

import creature_reference_corrections as subject

ROOT = Path(__file__).resolve().parents[2]


def committed_world():
    definitions = ROOT / "content/world/definitions"
    return tuple(
        json.loads((definitions / name).read_bytes())
        for name in ("reference.json", "declarations.json")
    )


class CreatureReferenceCorrectionsTest(unittest.TestCase):
    def test_applies_to_the_committed_world_and_is_idempotent(self):
        reference, declarations = committed_world()
        facts = subject.load_facts(ROOT)
        subject.apply(reference, declarations, facts)
        once = copy.deepcopy((reference, declarations))
        subject.apply(reference, declarations, facts)
        self.assertEqual(once, (reference, declarations))

    def test_refuses_a_changed_upstream_value(self):
        profile = {"speed": 90}
        with self.assertRaises(ValueError):
            subject._set(profile, ["speed"], 160, 0, "oteryn:creature.x")
        self.assertEqual({"speed": 90}, profile)


if __name__ == "__main__":
    unittest.main()
