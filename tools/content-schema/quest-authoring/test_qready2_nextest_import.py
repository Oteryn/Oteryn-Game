"""Qready2 proof import from CI nextest logs requires one PASS per real PG case."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

import quest_reward_use_proofs as proofs

ROOT = Path(__file__).resolve().parents[3]
PACKET = ROOT / 'tools/content-schema/quest-authoring/samples/completion-matrix/qready2-cases.json'
PG_ENV = '2026-12-10T11:55:01Z   OTERYN_TEST_POSTGRES_ADMIN_URL: ***'
RUN_SHA = subprocess.run(['git', '-C', str(ROOT), 'rev-parse', 'HEAD'], capture_output=True, text=True,
                         check=True).stdout.strip()
CHECKOUT = '2026-12-10T11:52:35Z [command]/usr/bin/git checkout --progress --force {}'
SUMMARY = '2026-12-10T12:15:02Z      Summary [ 592.081s] 116 tests run: 113 passed (2 slow), 3 failed, 1788 skipped'


class Qready2NextestImportTest(unittest.TestCase):
    def setUp(self):
        self.packet = json.loads(PACKET.read_text())
        line = ('2026-12-10T12:06:55Z         {} [  31.119s] ( 7/120) oteryn-gameplay-dispatch '
                'gameplay_transport::monk_save::postgres_tests::qready2_claims::{}')
        self.line = line
        self.lines = [line.format('PASS', case['test']) for case in self.packet['cases']]
        self.lines.append(line.format('FAIL', 'unrelated_case').replace('qready2_claims', 'prey_store'))

    def log(self, lines):
        return '\n'.join([CHECKOUT.format(RUN_SHA), PG_ENV, *lines, SUMMARY])

    def run_import(self, logs, batch=1, run_sha=RUN_SHA):
        return proofs.import_log(ROOT, self.packet, logs, batch, nextest=True, run_sha=run_sha)

    def test_ci_nextest_logs_qualify_each_batch(self):
        for batch in (1, 2, 3):
            proof = self.run_import([self.log(reversed(self.lines))], batch)
            self.assertTrue(proof['cases'])
            self.assertEqual(proof['run_sha'], RUN_SHA)
            self.assertEqual({case['duration_seconds'] for case in proof['cases']}, {31.119})
        with self.assertRaises(ValueError):
            proofs.import_log(ROOT, self.packet, self.log(self.lines), 1)
        half = len(self.lines) // 2
        split = self.run_import([self.log(self.lines[:half]), self.log(self.lines[half:])])
        self.assertTrue(split['cases'])

    def test_ci_nextest_missing_failed_retried_or_duplicated_case_is_rejected(self):
        first = self.packet['cases'][0]['test']
        bad_logs = (
            self.lines[1:],
            [self.line.format('FAIL', first)] + self.lines[1:],
            [self.line.format('TRY 2 PASS', first)] + self.lines[1:],
            [self.line.format('TRY 2 FL+LK', first)] + self.lines[1:],
            [self.line.format('TIMEOUT', first)] + self.lines[1:],
            [self.line.format('TIMEOUT-PASS', first)] + self.lines[1:],
            [self.line.format('XFAIL', first)] + self.lines[1:],
            [self.line.format('LEAK', first)] + self.lines[1:],
            self.lines + [self.lines[0]],
            [self.lines[0].replace('31.119s', '0.000s')] + self.lines[1:],
        )
        for bad in bad_logs:
            with self.subTest(first=bad[0][-60:]), self.assertRaises(ValueError):
                self.run_import([self.log(bad)])

    def test_ci_nextest_evidence_is_bound_to_the_run_commit_and_a_completed_pg_run(self):
        full = '\n'.join(self.lines)
        bad_runs = (
            ([self.log(self.lines)], None),
            ([self.log(self.lines)], '0' * 40),
            ([self.log(self.lines)], 'HEAD'),
            ([self.log(self.lines)], RUN_SHA[:8]),
            ([self.log(self.lines).replace(CHECKOUT.format(RUN_SHA), CHECKOUT.format('1' * 40))], RUN_SHA),
            ([self.log(self.lines).replace(CHECKOUT.format(RUN_SHA), '')], RUN_SHA),
            ([self.log(self.lines) + '\n' + CHECKOUT.format('1' * 40)], RUN_SHA),
            ([full + '\n' + SUMMARY], RUN_SHA),
            ([PG_ENV + '\n' + full], RUN_SHA),
            ([PG_ENV + '\n' + SUMMARY, full], RUN_SHA),
        )
        for logs, run_sha in bad_runs:
            with self.subTest(run_sha=run_sha, logs=len(logs)), self.assertRaises(ValueError):
                self.run_import(logs, run_sha=run_sha)

    def test_ci_nextest_rejects_a_test_source_that_differs_from_the_run_commit(self):
        with tempfile.TemporaryDirectory() as tmp:
            git = ['git', '-C', tmp, '-c', 'user.name=t', '-c', 'user.email=t@t']
            subprocess.run(['git', 'init', '-q', tmp], check=True)
            (Path(tmp) / 'case.rs').write_text('fn ran() {}\n')
            subprocess.run(git + ['add', 'case.rs'], check=True)
            subprocess.run(git + ['commit', '-qm', 'run'], check=True)
            proofs.assert_run_source(tmp, 'case.rs', 'HEAD')
            (Path(tmp) / 'case.rs').write_text('fn ran() {}\n// edited after the run\n')
            with self.assertRaises(ValueError):
                proofs.assert_run_source(tmp, 'case.rs', 'HEAD')

if __name__ == '__main__':
    unittest.main()
