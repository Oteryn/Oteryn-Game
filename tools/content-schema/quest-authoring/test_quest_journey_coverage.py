"""Keep W15d's published quest coverage in sync with the checked-in catalogue."""

import unittest

from quest_journey_coverage import MANIFEST, ROOT, render


class QuestJourneyCoverageTests(unittest.TestCase):
    def test_manifest_matches_content_and_test_evidence(self):
        path = ROOT / MANIFEST
        self.assertTrue(path.is_file(), "Generate the quest journey manifest first.")
        self.assertEqual(
            path.read_text(),
            render(),
            "Quest coverage changed. Regenerate with quest_journey_coverage.py.",
        )
