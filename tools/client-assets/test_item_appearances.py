import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import item_appearances
from import_assets import fields
from item_appearances import MANIFEST, OUTPUT, SOURCE, encode, generate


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

    def test_checked_inventory_and_pin(self):
        names = generate(check=True)
        inventory = json.loads(MANIFEST.read_bytes())
        self.assertEqual(len(names), 6)
        self.assertEqual(names, {row["name"] for row in inventory["files"]})
        self.assertEqual(inventory["file_count"], len(names))
        self.assertEqual(
            inventory["total_bytes"], sum(row["bytes"] for row in inventory["files"])
        )

    def test_stale_rust_pin_is_refused(self):
        with TemporaryDirectory() as directory:
            world = Path(directory) / "world.rs"
            world.write_text('pub const ITEM_SUPPLEMENT_SHA256: &str = "00";')
            with (
                patch.object(item_appearances, "WORLD", world),
                self.assertRaisesRegex(ValueError, "stale ITEM_SUPPLEMENT_SHA256"),
            ):
                generate(check=True)
