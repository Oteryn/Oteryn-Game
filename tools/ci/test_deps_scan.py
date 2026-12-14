"""Offline tests for the weekly dependency scanner."""

from http.client import IncompleteRead
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

from deps_scan import (ISSUE_BODY_LIMIT, CratesClient, cargo_documents, classify_version,
                       exact_pin, load_toml, lock_duplicates, parse_pins, render_report)


class DependencyScanTests(unittest.TestCase):
    def test_workflow_handles_advisory_errors_and_reuses_closed_issue(self):
        workflow = (Path(__file__).parents[2] / ".github/workflows/weekly-deps-scan.yml").read_text()
        self.assertNotIn("cargo audit fetch", workflow)
        self.assertNotIn("cargo deny fetch", workflow)
        self.assertNotIn("set -e", workflow.split("Capture advisory checks")[1].split("Build dependency report")[0])
        self.assertIn("exit status: %s", workflow)
        self.assertIn("state=all", workflow)
        self.assertNotIn("--slurp", workflow)
        self.assertNotIn("mapfile", workflow)
        self.assertIn("cfdb7ed4ccc7c7dce37759eae89dc5674b469b39", workflow)

    def test_version_classification(self):
        self.assertEqual(classify_version("1.2.3", "1.2.3"), "current")
        self.assertEqual(classify_version("1.2.3", "2.0.0"), "major")
        self.assertEqual(classify_version("1.2.3", "1.3.0"), "minor")
        self.assertEqual(classify_version("1.2.3", "1.2.4"), "patch")

    def test_only_explicit_registry_pins_are_scanned_and_alias_is_resolved(self):
        self.assertEqual(exact_pin("=1.2.3"), "1.2.3")
        self.assertIsNone(exact_pin("1.2.3"))
        document = {"dependencies": {
            "webpki": {"package": "rustls-webpki", "version": "=0.103.16"},
            "local": {"version": "=0.1.0", "path": "../local"},
            "num-bigint": "0.5.1",
        }}
        self.assertEqual(parse_pins(document), {"rustls-webpki": "0.103.16"})

    def test_cargo_multiline_inline_table_fallback_parses_exact_sqlx_snippet(self):
        snippet = '''[workspace.dependencies]
sqlx = {
    version = "=0.9.0",
    default-features = false,
    features = [
        "runtime-tokio",
        "tls-rustls-aws-lc-rs",
        "postgres",
        "migrate",
        "macros",
        "uuid",
    ],
}
'''
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "Cargo.toml"
            path.write_text(snippet)
            self.assertEqual(parse_pins(load_toml(path)), {"sqlx": "0.9.0"})

    def test_workspace_manifest_discovery_includes_tests_and_tools(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tests/member").mkdir(parents=True)
            (root / "tools/member").mkdir(parents=True)
            (root / "Cargo.toml").write_text('[workspace]\nmembers = ["tests/*", "tools/*"]\n')
            (root / "tests/member/Cargo.toml").write_text('[package]\nname="test"\nversion="0.1.0"\n')
            (root / "tools/member/Cargo.toml").write_text('[package]\nname="tool"\nversion="0.1.0"\n')
            paths = {path.relative_to(root).as_posix() for path, _ in cargo_documents(root)}
            self.assertEqual(paths, {"Cargo.toml", "tests/member/Cargo.toml",
                                     "tools/member/Cargo.toml"})

    def test_network_budget_stops_requests_and_incomplete_reads_propagate(self):
        with self.assertRaisesRegex(TimeoutError, "budget exhausted"):
            CratesClient(budget=0).latest("serde")
        with patch("deps_scan.urlopen", side_effect=IncompleteRead(b"x")):
            with self.assertRaises(IncompleteRead):
                CratesClient(budget=1).latest("serde")

    def test_crates_requests_are_paced_one_per_second(self):
        clock = [100.0]
        sleeps = []

        def sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        response = MagicMock()
        response.__enter__.return_value = io.BytesIO(b'{"crate": {"max_stable_version": "1.0.0"}}')
        with patch("deps_scan.time.monotonic", side_effect=lambda: clock[0]), \
                patch("deps_scan.time.sleep", side_effect=sleep), \
                patch("deps_scan.urlopen", return_value=response):
            client = CratesClient(budget=60)
            client.latest("a")
            response.__enter__.return_value = io.BytesIO(b'{"crate": {"max_stable_version": "1.0.0"}}')
            client.latest("b")
        self.assertEqual(sleeps[0], 0.0)
        self.assertGreaterEqual(sleeps[1], 1.0)

    def test_duplicate_detection_sorts_prereleases(self):
        lock = {"package": [{"name": "a", "version": "2.0.0-rc.1"},
                            {"name": "a", "version": "1.0.0"},
                            {"name": "b", "version": "1.0.0"}]}
        self.assertEqual(lock_duplicates(lock), {"a": ["1.0.0", "2.0.0-rc.1"]})

    def test_report_rendering(self):
        report = render_report([("serde", "1.0.0", "1.1.0", "minor")],
                               {"syn": ["1.0.0", "2.0.0"]},
                               ("1.80.0", "1.81.0", "minor"),
                               [("fork", "1.0.0", "1.0.1", "patch")],
                               [("missing", "timed out")], "audit finding", "deny finding")
        for text in ("# Weekly dependency scan", "`serde`", "`syn`", "Pinned: `1.80.0`",
                     "`fork`", "`missing`: timed out", "audit finding", "deny finding"):
            self.assertIn(text, report)

    def test_report_lists_known_accepted_advisories_before_tool_output(self):
        report = render_report([], {}, ("1.80.0", "1.80.0", "current"), [], [], "audit", "deny")
        section = report.index("## Known accepted advisories")
        self.assertLess(section, report.index("## cargo audit"))
        for advisory, crate in (("RUSTSEC-2026-0386", "tokio"),
                                ("RUSTSEC-2026-0459", "libsqlite3-sys")):
            self.assertIn(f"- `{advisory}` (`{crate}`):", report[section:])

    def test_oversized_report_keeps_tables_and_truncates_tool_output(self):
        dependencies = [(f"crate{i}", "1.0.0", "1.0.0", "current") for i in range(50)]
        report = render_report(dependencies, {}, ("1.80.0", "1.80.0", "current"), [], [],
                               "a" * 100_000, "d" * 100, "https://example.test/run/1")
        self.assertLessEqual(len(report), ISSUE_BODY_LIMIT)
        self.assertIn("| `crate49` |", report)
        self.assertIn("full output in [workflow run](https://example.test/run/1)", report)
        self.assertIn("d" * 100 + "\n```", report)
        notice = report.index("[truncated to fit the issue;")
        self.assertEqual(report[notice - 5:notice], "```\n\n")
        self.assertTrue(report.endswith("```\n"))

    def test_huge_duplicate_table_with_both_outputs_stays_within_limit(self):
        duplicates = {f"crate{i}": ["1.0.0", "2.0.0"] for i in range(2100)}
        report = render_report(
            [], duplicates, ("1.80.0", "1.80.0", "current"), [], [],
            "a" * 100_000, "d" * 100_000, "https://example.test/run/1",
        )
        self.assertLessEqual(len(report), ISSUE_BODY_LIMIT)

    def test_long_network_error_keeps_report_within_limit(self):
        report = render_report(
            [("serde", "1.0.0", "1.1.0", "minor")],
            {"syn": ["1.0.0", "2.0.0"]},
            ("1.80.0", "1.81.0", "minor"),
            [("fork", "1.0.0", "1.0.1", "patch")],
            [("serde", "HTTP Error 503: " + "x" * 70_000)],
            "a" * 100_000,
            "deny finding",
        )
        self.assertLessEqual(len(report), ISSUE_BODY_LIMIT)
        for row in ("| `serde` | `1.0.0` | `1.1.0` | minor |",
                    "- `syn`: `1.0.0`, `2.0.0`",
                    "- Pinned: `1.80.0`",
                    "- `fork` `1.0.0` → `1.0.1` (patch)",
                    "- `RUSTSEC-2026-0386` (`tokio`):"):
            self.assertIn(row, report)

    def test_report_within_limit_is_not_truncated(self):
        report = render_report([], {}, ("1.80.0", "1.80.0", "current"), [], [], "audit", "deny")
        self.assertNotIn("truncated", report)


if __name__ == "__main__":
    unittest.main()
