"""Stable seal IDs retain their original order and exact native identities."""

import json
import unittest

import verify_ice_seal_targets as seals


class IceSealTargetsTests(unittest.TestCase):
    def setUp(self):
        self.document = json.loads(seals.TARGETS.read_bytes())

    def test_ordered_identities_are_unique(self):
        targets = seals.declared_targets(self.document)
        self.assertEqual(len(targets), 198)
        self.assertEqual(len(set(targets)), len(targets))

    def test_reordering_without_changing_the_set_is_rejected(self):
        rows = self.document["seals"]
        rows[0], rows[1] = rows[1], rows[0]
        with self.assertRaisesRegex(ValueError, "stable seal ID order"):
            seals.declared_targets(self.document)

    def test_missing_or_malformed_identity_is_rejected(self):
        rows = self.document["seals"]
        with self.assertRaises(ValueError):
            seals.declared_targets({"seals": rows[:-1]})
        rows[0][1] = str(rows[0][1])
        with self.assertRaisesRegex(ValueError, "invalid seal map identity"):
            seals.declared_targets(self.document)


if __name__ == "__main__":
    unittest.main()
