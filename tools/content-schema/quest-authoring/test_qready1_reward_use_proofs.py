"""Qready1 proof import requires every real, successful, non-skipped PG case."""

import json
import re
import tempfile
import subprocess
import unittest
from pathlib import Path

import qready1_reward_use_proofs as lane
import quest_completion_matrix as matrix
import quest_reward_use_proofs as proofs
from quest_completion_matrix import load_reward_claims

ROOT = Path(__file__).resolve().parents[3]
RUN_SHA = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True, text=True,
                         check=True).stdout.strip()
NEXTEST_CHECKOUT = "2026-12-10T11:52:35Z [command]/usr/bin/git checkout --progress --force {}"
NEXTEST_PG_ENV = "2026-12-10T11:55:01Z   OTERYN_TEST_POSTGRES_ADMIN_URL: ***"
NEXTEST_SUMMARY = ("2026-12-10T12:15:02Z      Summary [ 592.081s] 116 tests run: "
                   "113 passed (2 slow), 3 failed, 1788 skipped")


class Qready1RewardUseProofTest(unittest.TestCase):
    def setUp(self):
        source = (ROOT / lane.TEST).read_text()
        self.markers = re.findall(
            r"POSTGRES_CASE_COMPLETED (qready1_\w+) duration=", source
        )
        self.log = (
            "\n".join(
                f"POSTGRES_CASE_COMPLETED {marker} duration=1.25s success=true"
                for marker in self.markers
            )
            + "\ntest result: ok. 17 passed; 0 failed;\n"
        )

    def test_complete_log_qualifies_every_owned_claim_in_existing_proof_loader(self):
        proof = lane.generate(ROOT, self.log)
        bindings = json.loads((ROOT / lane.BINDINGS).read_text())["bindings"]
        expected = {row["claim"] for row in bindings}
        self.assertEqual(expected, {row["claim_key"] for row in proof["cases"]})
        self.assertEqual(17, len({row["test"] for row in proof["cases"]}))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            test = root / lane.TEST
            test.parent.mkdir(parents=True)
            test.write_bytes((ROOT / lane.TEST).read_bytes())
            path = root / proofs.PROOFS / "qready1.json"
            path.parent.mkdir(parents=True)
            path.write_text(json.dumps(proof))
            self.assertEqual(expected, proofs.load(root, load_reward_claims(ROOT)))

    def test_committed_pg_proof_promotes_all_17_owned_quests(self):
        proof = json.loads((ROOT / proofs.PROOFS / "qready1.json").read_text())
        expected = {
            row["claim"]
            for row in json.loads((ROOT / lane.BINDINGS).read_text())["bindings"]
        }
        self.assertEqual(expected, {row["claim_key"] for row in proof["cases"]})
        titles = {row["wiki_title"] for row in proof["cases"]}
        self.assertEqual(17, len(titles))
        rows = [
            row
            for row in matrix.expected(ROOT)["records"]
            if row["wiki_title"] in titles
        ]
        self.assertEqual(17, len(rows))
        self.assertTrue(
            all(
                row["implementation_state"] == "REWARD_CLAIM_USE_VERIFIED"
                for row in rows
            )
        )

    def test_skipped_duration_is_rejected(self):
        with self.assertRaises(ValueError):
            lane.generate(
                ROOT, self.log.replace("duration=1.25s", "duration=0.001s", 1)
            )

    def test_missing_marker_is_rejected(self):
        with self.assertRaises(ValueError):
            lane.generate(ROOT, self.log.replace(self.markers[0], "MISSING", 1))

    def test_duplicate_marker_is_rejected(self):
        with self.assertRaises(ValueError):
            lane.generate(ROOT, self.log + self.log.splitlines()[0])

    def test_failed_case_is_rejected_even_with_an_inconsistent_passing_summary(self):
        with self.assertRaises(ValueError):
            lane.generate(ROOT, self.log.replace("success=true", "success=false", 1))

    def test_partial_or_failed_run_is_rejected(self):
        for summary in ("16 passed; 0 failed;", "17 passed; 1 failed;"):
            with self.subTest(summary=summary), self.assertRaises(ValueError):
                lane.generate(ROOT, self.log.replace("17 passed; 0 failed;", summary))

    def test_combined_pg_run_requires_complete_test_headers(self):
        prefix = "test gameplay_transport::postgres_tests::"
        headers = [
            f"{prefix}qready1_reward_claims::{marker}_exact_reward_once ... "
            for marker in self.markers
        ]
        headers.append(f"{prefix}m35_claim_sets::m35_alawar ... ")
        # The module also holds cases outside the owned claims; a run of it lists them.
        headers.append(f"{prefix}qready1_reward_claims::outfox_shipped_cache_mints_mining_helmet_once ... ")
        log = "\n".join(headers) + "\n" + self.log.replace("17 passed", "19 passed")
        self.assertEqual(lane.generate(ROOT, log), lane.generate(ROOT, self.log))
        for bad_log in (log.replace(headers[0], headers[1]),
                        log.replace(headers[0], f"{prefix}another_module::{self.markers[0]} ... "),
                        log.replace("0 failed", "1 failed")):
            with self.subTest(log=bad_log), self.assertRaises(ValueError):
                lane.generate(ROOT, bad_log)

    def nextest_log(self):
        prefix = "2026-12-10T12:06:55Z         {} [  18.339s] ( 1/9) oteryn-gameplay-dispatch "
        path = "gameplay_transport::monk_save::postgres_tests::qready1_reward_claims::"
        lines = [prefix.format("PASS") + f"{path}{marker}_exact_reward_once" for marker in self.markers]
        lines.append(prefix.format("PASS") + path + "outfox_shipped_cache_mints_mining_helmet_once")
        lines.append(prefix.format("FAIL") + "gameplay_transport::postgres_tests::prey_store::retry")
        return lines

    @staticmethod
    def pg_log(lines):
        return "\n".join([NEXTEST_CHECKOUT.format(RUN_SHA), NEXTEST_PG_ENV, *lines, NEXTEST_SUMMARY])

    def test_ci_nextest_partition_logs_qualify_every_owned_claim(self):
        lines = self.nextest_log()
        proof = lane.generate(ROOT, [self.pg_log(lines[8:]), self.pg_log(lines[:8])],
                              nextest=True, run_sha=RUN_SHA)
        self.assertEqual(proof["run_sha"], RUN_SHA)
        expected = lane.generate(ROOT, self.log)
        self.assertEqual([{k: v for k, v in case.items() if k != "duration_seconds"} for case in proof["cases"]],
                         [{k: v for k, v in case.items() if k != "duration_seconds"} for case in expected["cases"]])
        self.assertEqual({case["duration_seconds"] for case in proof["cases"]}, {18.339})
        with self.assertRaises(ValueError):
            lane.generate(ROOT, "\n".join(lines), nextest=False)

    def test_ci_nextest_missing_failed_retried_or_duplicated_case_is_rejected(self):
        lines = self.nextest_log()
        bad_logs = (
            lines[1:],
            [lines[0].replace(" PASS ", " FAIL ")] + lines[1:],
            [lines[0].replace(" PASS ", " TRY 2 PASS ")] + lines[1:],
            [lines[0].replace(" PASS ", " TRY 2 FL+LK ")] + lines[1:],
            [lines[0].replace(" PASS ", " TIMEOUT ")] + lines[1:],
            [lines[0].replace(" PASS ", " TIMEOUT-PASS ")] + lines[1:],
            [lines[0].replace(" PASS ", " XFAIL ")] + lines[1:],
            lines + [lines[0]],
            [lines[0].replace("18.339s", "0.000s")] + lines[1:],
        )
        for bad in bad_logs:
            with self.subTest(first=bad[0][-60:]), self.assertRaises(ValueError):
                lane.generate(ROOT, [self.pg_log(bad)], nextest=True, run_sha=RUN_SHA)
        other_run = self.pg_log(lines).replace(NEXTEST_CHECKOUT.format(RUN_SHA), NEXTEST_CHECKOUT.format("1" * 40))
        for logs, run_sha in (([self.pg_log(lines)], None), ([self.pg_log(lines)], "0" * 40),
                              ([self.pg_log(lines)], "HEAD"), ([other_run], RUN_SHA),
                              (["\n".join([NEXTEST_CHECKOUT.format(RUN_SHA)] + lines + [NEXTEST_SUMMARY])], RUN_SHA),
                              (["\n".join([NEXTEST_CHECKOUT.format(RUN_SHA), NEXTEST_PG_ENV] + lines)], RUN_SHA)):
            with self.subTest(run_sha=run_sha), self.assertRaises(ValueError):
                lane.generate(ROOT, logs, nextest=True, run_sha=run_sha)

    def test_focused_refresh_preserves_unselected_evidence(self):
        previous = lane.generate(ROOT, self.log)
        selected = "qready1_circle_room_quest_exact_reward_once"
        log = ("POSTGRES_CASE_COMPLETED qready1_circle_room_quest "
               "duration=2.5s success=true\n"
               "test result: ok. 1 passed; 0 failed;\n")
        refreshed = lane.generate(ROOT, log, selected={selected}, previous=previous)
        for bad_log in (log.replace('success=true', 'success=false'),
                        log.replace('duration=2.5s', 'duration=0.001s'),
                        log.replace('1 passed', '0 passed'),
                        log.replace('qready1_circle_room_quest', 'missing_marker')):
            with self.subTest(log=bad_log), self.assertRaises(ValueError):
                lane.generate(ROOT, bad_log, selected={selected}, previous=previous)
        for before, after in zip(previous["cases"], refreshed["cases"]):
            if before["test"] == selected:
                self.assertEqual(after["duration_seconds"], 2.5)
            else:
                self.assertEqual(before, after)
        previous["cases"][0]["claim_sha256"] = "stale"
        with self.assertRaises(ValueError):
            lane.generate(ROOT, log, selected={selected}, previous=previous)
        previous['test_sha256'] = 'changed'
        with self.assertRaises(ValueError):
            lane.generate(ROOT, log, selected={selected}, previous=previous)
