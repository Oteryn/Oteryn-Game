"""Composition guards for indexed rows and their real-capture consumers."""
from pathlib import Path
import os
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
PHASES = ROOT / 'apps/game-server/src/qualification/client_phases'


def packet_body(source):
    match = re.search(r'pub\(super\) async fn run_packet\b', source)
    if not match:
        return None
    start = source.index('{', match.start())
    depth, end = 1, start + 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]


class IndexedVerdictTests(unittest.TestCase):
    def test_shared_result_adapter_preserves_concrete_errors_and_elapsed(self):
        source = (PHASES / 'indexed_result.rs').read_text()
        self.assertIn('Future<Output = Result<T, E>>', source)
        self.assertIn('Result<Result<T, E>, tokio::time::error::Elapsed>', source)
        self.assertNotIn('Future<Output = TestResult<T>>', source)
        self.assertIn('source: Box<dyn Error>', source)
        self.assertIn('Some(self.source.as_ref())', source)

    def test_remembered_failure_has_a_verdict_even_when_reporter_emits_only_gap(self):
        source = (PHASES / 'indexed_verdict.rs').read_text()
        self.assertIn('state.stall.is_some() && state.pending.is_empty()', source)
        self.assertIn('watch.ensure_failure_verdict();', source)
        self.assertIn('observed-error-without-verdict', source)

    def test_expired_wait_is_excluded_from_next_phase_idle_time(self):
        source = (PHASES / 'verdict.rs').read_text()
        self.assertRegex(source, r'idle_until\s*\.map_or\(last, \|until\| last\.max\(until\)\)\s*\.elapsed\(\)')

    def test_every_indexed_dispatch_enters_its_scenario_watch(self):
        source = (PHASES / 'world.rs').read_text()
        calls = set(re.findall(r'((?:full|client)_row_\w+)::run_packet', source))
        wrapped = dict(re.findall(
            r'verdict::indexed\(\s*"([A-Z]\d\d[a-z]?\.(?:full|client))",\s*async \{\s*((?:full|client)_row_\w+)::run_packet', source
        ))
        self.assertEqual(calls, set(wrapped.values()))
        for scenario, module in wrapped.items():
            kind, _, row = module.partition('_row_')
            self.assertEqual(scenario, row[0].upper() + row[1:] + '.' + kind)

    def test_row_timeouts_observe_typed_errors_before_reporter_formatting(self):
        for path in PHASES.glob('*_row_*.rs'):
            body = packet_body(path.read_text())
            if body is not None:
                with self.subTest(path=path.name):
                    self.assertNotIn('tokio::time::timeout(', body)
        shared = (PHASES / 'client_row_s13c.rs').read_text()
        self.assertIn('indexed_timeout(Duration::from_secs(420), flow(clients))', shared)
        self.assertIn('shared_failure("S13-party-observation")', shared)

    def test_offline_recovery_uses_its_780_second_bound_in_both_rows(self):
        for name in ['full_row_c15', 'client_row_c15']:
            source = (PHASES / (name + '.rs')).read_text()
            with self.subTest(row=name):
                self.assertRegex(source, r'bounded_wait\(\s*tokio::time::Instant::now\(\)\s*\+\s*Duration::from_secs\(780\),\s*"offline-recovery"')
                self.assertIn('sleep(Duration::from_secs(780))', source)

    def test_runner_selects_all_capture_consuming_packages(self):
        source = (ROOT / 'tools/qualification/e2e_all/run.sh').read_text()
        for package in ['oteryn-client-runtime', 'oteryn-client-domain', 'oteryn-client-ui',
                        'oteryn-client', 'oteryn-session', 'oteryn-dev-client']:
            with self.subTest(package=package):
                self.assertRegex(source, r'-p ' + package + r'(?:\s|$)')
        self.assertIn('export E2E_ALL_CAPTURE_DIR=', source)
        self.assertIn('client_status=$?', source)

    def test_selected_i06_client_cannot_pass_with_a_skipped_or_projection_only_replay(self):
        runner = ROOT / 'tools/qualification/e2e_all/run.sh'
        with tempfile.TemporaryDirectory() as workspace:
            root = Path(workspace)
            path = root / 'tools/qualification/e2e_all'
            node = path.parent / 'node_boot/run.sh'
            path.mkdir(parents=True)
            node.parent.mkdir()
            (path / 'run.sh').write_text(runner.read_text())
            (path / 'report.py').write_text(
                'import sys\nraise SystemExit(int(sys.argv[sys.argv.index("--client-status") + 1]))\n'
            )
            cargo = root / 'cargo'
            cargo.write_text('#!/usr/bin/env bash\nprintf "test result: ok. 1 passed; 0 failed; 0 ignored;\\n"\n')
            cargo.chmod(0o700)
            for batch, node_log, expected in [
                ('117:1', '', 1),
                ('all', '', 1),
                ('116:2', 'SEAM_EVIDENCE I06_CAPTURE_READY diagnostic-only', 1),
                ('117:1', 'SEAM_EVIDENCE e2e_all scenario=I06.client status=FAIL seconds=0', 1),
                ('118:1', '', 0),
            ]:
                with self.subTest(batch=batch, node_log=node_log):
                    node.write_text(f"printf '%s\\n' '{node_log}'\n")
                    completed = subprocess.run(
                        ['bash', str(path / 'run.sh')],
                        env={**os.environ, 'CARGO': str(cargo), 'NODE_BOOT_E2E_ONLY': 'rows',
                             'OTERYN_E2E_ROW_BATCH': batch},
                        capture_output=True, text=True,
                    )
                    self.assertEqual(completed.returncode, expected, completed.stdout + completed.stderr)

    def test_real_c16_captures_do_not_write_fabricated_ids_or_repeat_full_packets(self):
        source = (PHASES / 'client_row_c16c.rs').read_text()
        self.assertIn('status=MISSING-CLIENT', source)
        self.assertNotIn('std::fs::write', source)
        for name in ['client_row_c16c', 'client_row_c16d']:
            self.assertNotIn('full_e2ef5::run(', (PHASES / (name + '.rs')).read_text())


if __name__ == '__main__':
    unittest.main()
