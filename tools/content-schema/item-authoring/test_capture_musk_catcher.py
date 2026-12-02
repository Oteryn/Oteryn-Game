"""Checks for the source-only Musk Catcher receipt."""

import json
import unittest

import capture_musk_catcher as capture


class MuskCatcherReceiptTests(unittest.TestCase):
    def test_existing_asset_contains_same_sheet_cell_under_a_different_sprite_id(self):
        receipt = json.loads(capture.RECEIPT.read_bytes())
        compatibility = capture.inspect_pinned_assets(
            capture.PINNED_ASSETS, receipt["live"]["sprite"]
        )
        self.assertEqual(compatibility, receipt["pinned_15_30"])
        self.assertEqual(compatibility["sprite"]["sprite_id"], 212653)
        self.assertEqual(compatibility["sprite"]["slot"], 56)
        self.assertEqual(
            compatibility["appearance_ids_with_same_sprite"],
            [17670, 17672, 17673, 17674, 17675],
        )
        self.assertFalse(compatibility["object_id_present"])
        self.assertEqual(receipt["authority"], "SOURCE_OBSERVATION_ONLY")

    def test_rejects_a_filename_match_with_a_different_digest(self):
        receipt = json.loads(capture.RECEIPT.read_bytes())
        receipt["live"]["sprite"]["sheet_sha256"] = "0" * 64
        with self.assertRaisesRegex(ValueError, "sprite sheet digest"):
            capture.inspect_pinned_assets(
                capture.PINNED_ASSETS, receipt["live"]["sprite"]
            )


if __name__ == "__main__":
    unittest.main()
