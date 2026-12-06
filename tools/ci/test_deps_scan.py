"""Offline tests for the weekly dependency scanner."""

import unittest

from deps_scan import classify_version, exact_pin, lock_duplicates, parse_pins, render_report


class DependencyScanTests(unittest.TestCase):
    def test_version_classification(self):
        self.assertEqual(classify_version("1.2.3", "1.2.3"), "current")
        self.assertEqual(classify_version("1.2.3", "2.0.0"), "major")
        self.assertEqual(classify_version("1.2.3", "1.3.0"), "minor")
        self.assertEqual(classify_version("1.2.3", "1.2.4"), "patch")

    def test_exact_pin_parsing(self):
        self.assertEqual(exact_pin("=1.2.3"), "1.2.3")
        self.assertEqual(exact_pin({"version": "1.2.3", "features": ["x"]}), "1.2.3")
        self.assertIsNone(exact_pin("^1.2"))
        self.assertIsNone(exact_pin({"path": "local"}))
        document = {"workspace": {"dependencies": {"one": "1.2.3", "two": "1"}},
                    "dependencies": {"three": "=3.2.1"},
                    "target": {"cfg(unix)": {"dev-dependencies": {"four": "4.0.0"}}}}
        self.assertEqual(parse_pins(document),
                         {"one": "1.2.3", "three": "3.2.1", "four": "4.0.0"})

    def test_duplicate_detection(self):
        lock = {"package": [{"name": "a", "version": "1.0.0"},
                            {"name": "a", "version": "2.0.0"},
                            {"name": "b", "version": "1.0.0"}]}
        self.assertEqual(lock_duplicates(lock), {"a": ["1.0.0", "2.0.0"]})

    def test_report_rendering(self):
        report = render_report([("serde", "1.0.0", "1.1.0", "minor")],
                               {"syn": ["1.0.0", "2.0.0"]},
                               ("1.80.0", "1.81.0", "minor"),
                               [("fork", "1.0.0", "1.0.1", "patch")],
                               [("missing", "timed out")], "audit finding", "deny finding")
        for text in ("# Weekly dependency scan", "`serde`", "`syn`", "Pinned: `1.80.0`",
                     "`fork`", "`missing`: timed out", "audit finding", "deny finding"):
            self.assertIn(text, report)


if __name__ == "__main__":
    unittest.main()
