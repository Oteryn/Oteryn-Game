import json
import tempfile
import unittest
import zipfile
from pathlib import Path

from perf_regression import compare, summarize


class PerformanceTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def report(self, name, slow=5000, cap=0, events="", archive=False):
        root = self.root / name
        root.mkdir()
        (root / "events.jsonl").write_text(events)
        (root / "frames.csv").write_text(
            "id,dt_us,focus\n1,200000,true\n"
            + "".join(f"{i},5000,true\n" for i in range(2, 201))
            + f"201,{slow},true\n"
        )
        (root / "samples.jsonl").write_text("\n".join(json.dumps({
            "frame_id": end, "phase": "playing", "cap_fps": cap,
            "frame": {"focused": True, "window_px": [800, 600],
                      "present": "Immediate", "vsync": False},
            "machine": {"cpu_process_pct": 12, "gpu_process_pct": None},
            "gpu": {"backend": "Vulkan", "ui_p95_us": 123},
            "heap": {"allocations": 600},
        }) for end in (1, 201)))
        if archive:
            path = root.with_suffix(".zip")
            with zipfile.ZipFile(path, "w") as out:
                for file in root.iterdir():
                    out.write(file, file.name)
            return path
        return root

    def test_metrics_and_warmup(self):
        _, count, metrics = summarize(self.report("a", archive=True))
        self.assertEqual(count, 200)
        self.assertEqual(metrics["fps"], 200)
        self.assertEqual(metrics["allocations_per_frame"], 3)
        self.assertEqual(metrics["cpu_process_pct"], 12)
        self.assertEqual(metrics["ui_p95_us"], 123)
        self.assertNotIn("gpu_process_pct", metrics)

    def test_slow_tail_fails_without_major_average_change(self):
        baseline = self.report("a")
        candidate = self.report("b", slow=15000, archive=True)
        self.assertEqual(summarize(candidate)[2]["fps_1pct_low"], 100)
        self.assertEqual(compare(baseline, candidate, 5), 1)
        self.assertEqual(compare(candidate, baseline, 5), 0)

    def test_incompatible_settings(self):
        with self.assertRaisesRegex(ValueError, "cap"):
            compare(self.report("a"), self.report("b", cap=60), 5)

    def test_profile_excluded(self):
        with self.assertRaisesRegex(ValueError, "120"):
            summarize(self.report("a", events='{"type":"profile_requested","frame":2}'))


if __name__ == "__main__":
    unittest.main()
