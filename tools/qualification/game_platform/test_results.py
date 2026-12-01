"""Exercise the real lifecycle result writer: later failures dominate blockers."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class ResultPrecedence(unittest.TestCase):
    def test_native_receipt_count_requires_both_fresh_sessions(self):
        lifecycle = Path(__file__).with_name("lifecycle.sh")
        with tempfile.TemporaryDirectory() as directory:
            result = Path(directory) / "result"
            for count in ("1", "3", "2"):
                with self.subTest(count=count):
                    completed = subprocess.run(
                        ["bash", "-c",
                         'source "$1"; game_platform_native_check game_receipts "$2" 2 '
                         'expected_two_fresh_game_sessions game',
                         "bash", str(lifecycle), count],
                        env={**os.environ, "GAME_PLATFORM_RESULT_FILE": str(result)},
                        capture_output=True, text=True, check=False,
                    )
                    passed = count == "2"
                    self.assertEqual(completed.returncode, 0 if passed else 1)
                    self.assertEqual(
                        completed.stdout,
                        "GAME_PLATFORM_EVIDENCE flow=native_entry step=game_receipts "
                        + ("result=PASS cause=none root=none\n" if passed else
                           "result=FAIL cause=expected_two_fresh_game_sessions root=game\n"),
                    )
                    if not passed:
                        self.assertEqual(
                            result.read_text(),
                            "GAME_PLATFORM_RESULT=FAIL flow=game_platform_native_entry "
                            "reason=expected_two_fresh_game_sessions\n",
                        )

    def test_failure_overrides_every_prior_outcome(self):
        lifecycle = Path(__file__).with_name("lifecycle.sh")
        for reason in ("node_exited_during_native", "journey_assertion_failed", "blocker_result_missing"):
            for previous in ("", "GAME_PLATFORM_RESULT=PASS\n", "GAME_PLATFORM_RESULT=BLOCKED owner=Platform what=source:1\n", "GAME_PLATFORM_RESULT=FAIL flow=earlier reason=earlier\n"):
                with self.subTest(reason=reason, previous=previous), tempfile.TemporaryDirectory() as directory:
                    result = Path(directory) / "result"
                    if previous:
                        result.write_text(previous)
                    completed = subprocess.run(
                        ["bash", "-c", 'source "$1"; game_platform_fail native_device_rotation "$2"', "bash", str(lifecycle), reason],
                        env={**os.environ, "GAME_PLATFORM_RESULT_FILE": str(result)},
                        capture_output=True, check=False,
                    )
                    self.assertEqual(completed.returncode, 1)
                    self.assertEqual(completed.stdout, b"")
                    self.assertEqual(result.read_text(), f"GAME_PLATFORM_RESULT=FAIL flow=native_device_rotation reason={reason}\n")


if __name__ == "__main__":
    unittest.main()
