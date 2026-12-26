"""Generated hireling targets and the immutable SQL must agree with the capture."""

import json
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import generate_wrapped_catalogue as wrapped


class WrappedCatalogueTests(unittest.TestCase):
    def test_json_and_sql_reproduce_from_capture(self):
        capture = json.loads(wrapped.CAPTURE.read_bytes())
        data, sql = wrapped.generate(capture, wrapped.CATALOGUE.read_text())
        self.assertEqual(data.encode(), wrapped.OUTPUT.read_bytes())
        ids = json.loads(data)["wrapped_trade_item_ids"]
        self.assertEqual(len(ids), 18)
        self.assertEqual(
            ids,
            sorted({row["offered_item_id"] for row in capture["wrapped_trade_items"]}),
        )
        wrapped.check_sql(sql)

    def test_generator_refuses_changed_sql_even_in_write_mode(self):
        with TemporaryDirectory() as directory:
            migration = Path(directory) / "migration.sql"
            output = Path(directory) / "targets.json"
            raw = wrapped.MIGRATION.read_bytes().replace(
                wrapped.SQL_BEGIN.encode(), wrapped.SQL_BEGIN.encode() + b"\n"
            )
            migration.write_bytes(raw)
            with (
                patch.object(wrapped, "MIGRATION", migration),
                patch.object(wrapped, "OUTPUT", output),
                patch.object(sys, "argv", ["generate_wrapped_catalogue.py"]),
                self.assertRaisesRegex(ValueError, "GENERATED_DRIFT"),
            ):
                wrapped.main()
            self.assertEqual(migration.read_bytes(), raw)
            self.assertFalse(output.exists())

    def test_check_detects_json_drift_without_overwriting(self):
        with TemporaryDirectory() as directory:
            output = Path(directory) / "targets.json"
            output.write_bytes(b"{}")
            with (
                patch.object(wrapped, "OUTPUT", output),
                patch.object(sys, "argv", ["generate_wrapped_catalogue.py", "--check"]),
                self.assertRaisesRegex(ValueError, "GENERATED_DRIFT"),
            ):
                wrapped.main()
            self.assertEqual(output.read_bytes(), b"{}")


if __name__ == "__main__":
    unittest.main()
