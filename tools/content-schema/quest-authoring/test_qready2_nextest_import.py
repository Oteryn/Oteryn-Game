"""Qready2 proof import from CI nextest logs requires one PASS per real PG case."""

import json
import unittest
from pathlib import Path

import quest_reward_use_proofs as proofs

ROOT = Path(__file__).resolve().parents[3]
PACKET = ROOT / 'tools/content-schema/quest-authoring/samples/completion-matrix/qready2-cases.json'


class Qready2NextestImportTest(unittest.TestCase):
    def setUp(self):
        self.packet = json.loads(PACKET.read_text())
        line = ('2026-12-10T12:06:55Z         {} [  31.119s] ( 7/120) oteryn-gameplay-dispatch '
                'gameplay_transport::monk_save::postgres_tests::qready2_claims::{}')
        self.line = line
        self.lines = [line.format('PASS', case['test']) for case in self.packet['cases']]
        self.lines.append(line.format('FAIL', 'unrelated_case').replace('qready2_claims', 'prey_store'))

    def test_ci_nextest_logs_qualify_each_batch(self):
        for batch in (1, 2, 3):
            proof = proofs.import_log(ROOT, self.packet, '\n'.join(reversed(self.lines)), batch, nextest=True)
            self.assertTrue(proof['cases'])
            self.assertEqual({case['duration_seconds'] for case in proof['cases']}, {31.119})
        with self.assertRaises(ValueError):
            proofs.import_log(ROOT, self.packet, '\n'.join(self.lines), 1)

    def test_ci_nextest_missing_failed_retried_or_duplicated_case_is_rejected(self):
        first = self.packet['cases'][0]['test']
        bad_logs = (
            self.lines[1:],
            [self.line.format('FAIL', first)] + self.lines[1:],
            [self.line.format('TRY 2 PASS', first)] + self.lines[1:],
            [self.line.format('TIMEOUT', first)] + self.lines[1:],
            self.lines + [self.lines[0]],
            [self.lines[0].replace('31.119s', '0.000s')] + self.lines[1:],
        )
        for bad in bad_logs:
            with self.subTest(first=bad[0][-60:]), self.assertRaises(ValueError):
                proofs.import_log(ROOT, self.packet, '\n'.join(bad), 1, nextest=True)


if __name__ == '__main__':
    unittest.main()
