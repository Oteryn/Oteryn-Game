import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import qualify


class MutationRatchetTests(unittest.TestCase):
    def run_check(self, summary, *, exclude=False, complete=True):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shard_output = root / "mutants.out"
            shard_output.mkdir()
            mutant = {
                "name": "rules.rs:1:1: example mutant",
                "package": "oteryn-gameplay-housing",
                "file": "rules.rs",
            }
            files = {
                root / "baseline.json": {"housing": 0},
                root / "exclusions.json": {
                    "housing": {mutant["name"]: "Equivalent."} if exclude else {}
                },
                shard_output / "mutants.json": [mutant],
                shard_output / "outcomes.json": {
                    "cargo_mutants_version": "27.1.0",
                    "end_time": "finished" if complete else None,
                    "outcomes": [
                        {"scenario": "Baseline", "summary": "Success"},
                        {"scenario": {"Mutant": mutant}, "summary": summary},
                    ],
                },
            }
            for path, content in files.items():
                path.write_text(json.dumps(content), encoding="utf-8")

            output = io.StringIO()
            with (
                patch.object(qualify, "HERE", root),
                patch.object(qualify, "shard", return_value=(0, root)),
                contextlib.redirect_stdout(output),
            ):
                result = qualify.main("unused", "27.1.0", ["--check", "--output", tmp])
            (report_path,) = root.glob("*/summary.json")
            report = qualify.read_json(report_path)["crates"]["housing"]
            return result, report, output.getvalue()

    def test_increase_fails_and_preserves_per_file_counts(self):
        result, report, output = self.run_check("MissedMutant")
        self.assertEqual(result, 1)
        self.assertEqual(report["files"]["rules.rs"]["missed"], 1)
        self.assertIn("exceeds baseline 0", output)

    def test_equivalent_mutant_must_still_survive(self):
        result, report, _ = self.run_check("MissedMutant", exclude=True)
        self.assertEqual(result, 0)
        self.assertEqual(report["ratchet_missed"], 0)
        self.assertEqual(report["totals"]["missed"], 1)

        result, _, output = self.run_check("CaughtMutant", exclude=True)
        self.assertEqual(result, 1)
        self.assertIn("remove stale exclusion", output)

    def test_incomplete_or_timed_out_run_fails(self):
        for scenario in [("CaughtMutant", False), ("Timeout", True)]:
            summary, complete = scenario
            with self.subTest(scenario=scenario):
                result, _, _ = self.run_check(summary, complete=complete)
                self.assertEqual(result, 1)
