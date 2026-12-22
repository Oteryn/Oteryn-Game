"""Keep W15d's published quest coverage in sync with the checked-in catalogue."""

import json
from pathlib import Path
import tempfile
import unittest

from quest_journey_coverage import JOURNEYS, MANIFEST, ROOT, evidence, render


class QuestJourneyCoverageTests(unittest.TestCase):
    def test_manifest_matches_content_and_test_evidence(self):
        path = ROOT / MANIFEST
        self.assertTrue(path.is_file(), "Generate the quest journey manifest first.")
        self.assertEqual(
            path.read_text(),
            render(),
            "Quest coverage changed. Regenerate with quest_journey_coverage.py.",
        )

    def test_journey_documents_are_evidence(self):
        # The registered rows name test files, so the scratch root needs the real ones.
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            (root / "crates").symlink_to(ROOT / "crates")
            directory = root / JOURNEYS
            directory.mkdir(parents=True)
            known = _Everything()
            rows = evidence(root, known)
            document = {"quest": "oteryn:quest.example", "coverage": "journey", "scope": "All."}
            (directory / "example.json").write_text(json.dumps(document))
            added = evidence(root, known)
            self.assertEqual(added.pop("oteryn:quest.example")[::2], ("Journey", "All."))
            self.assertEqual(added, rows)

            with self.assertRaisesRegex(ValueError, "example.json"):
                evidence(root, rows.keys())
            document["quest"] = next(iter(rows))
            (directory / "example.json").write_text(json.dumps(document))
            with self.assertRaisesRegex(ValueError, "duplicate"):
                evidence(root, known)


class _Everything:
    def __contains__(self, key):
        return True
