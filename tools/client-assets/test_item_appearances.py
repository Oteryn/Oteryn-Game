import json
import unittest

from import_assets import fields
from item_appearances import OUTPUT, SOURCE, encode


class ItemAppearancesTest(unittest.TestCase):
    def test_exact_captured_rows(self):
        items = json.loads(SOURCE.read_bytes())["items"]
        expected = [(1, bytes.fromhex(row["raw_hex"])) for row in items.values()]
        self.assertEqual(len(expected), 73)
        self.assertEqual(list(fields(OUTPUT.read_bytes())), expected)
        self.assertEqual(encode(items), OUTPUT.read_bytes())

    def test_mismatched_id_is_refused(self):
        items = json.loads(SOURCE.read_bytes())["items"]
        items["55131"] = items["55132"]
        with self.assertRaisesRegex(ValueError, "55131"):
            encode(items)
