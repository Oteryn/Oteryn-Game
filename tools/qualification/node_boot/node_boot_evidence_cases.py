"""Fixtures for the node boot summary and timeline tools."""

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest.mock import patch

from node_boot_test_support import HERE, RUN_TEXT, bash, function, load


class CloudRunSummaryTests(unittest.TestCase):
    def test_cloud_uses_first_eligible_work_parent(self):
        cloud = (HERE / "cloud_run.sh").read_text()
        helper = cloud[cloud.index("select_work_parent()"):cloud.index("summarize()")]
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp, "work")
            work.mkdir()
            alias = Path(temp, "alias")
            alias.symlink_to(work, target_is_directory=True)
            foreign = Path(temp, "foreign")
            foreign.mkdir()
            command = helper + textwrap.dedent("""
                stat() {
                    if [[ "${@: -1}" == "$foreign" ]]; then
                        printf '424242\n'
                    else
                        printf '0\n'
                    fi
                }
                foreign="$1/foreign"
                select_work_parent /srv "$1/missing" "$foreign" "$1/alias" /tmp
                """)
            result = subprocess.run(["bash", "-c", command, "test", temp],
                                    check=True, capture_output=True, text=True)
            self.assertEqual(result.stdout.strip(), str(work.resolve()))

    def test_qualification_shared_logout_has_explicit_fixture_retry_path(self):
        world = HERE.parents[2] / 'apps/game-server/src/qualification/client_phases/world.rs'
        source = world.read_text()
        self.assertIn('async fn logout_once(', source)
        self.assertIn('async fn fixture_logout_retrying_busy_observed(', source)
        self.assertIn('FIXTURE_RETRY step=logout reason=busy', source)

    def test_selected_batch_requires_its_own_unique_verdict(self):
        cases = [
            ('0:0', '', 'empty-batch'),
            ('900:1', '', 'empty-batch'),
            ('184', '', 'malformed-batch'),
            ('1:1', '', 'missing-verdict'),
            ('1:1', 'SEAM_EVIDENCE e2e_all scenario=C12.full status=PASS\n', 'missing-verdict'),
            ('1:1', 'SEAM_EVIDENCE e2e_all scenario=C03.full status=PASS\n' * 2, 'duplicate-verdict'),
            ('1:1', 'SEAM_EVIDENCE e2e_all scenario=C03.full status=PASS\n', ''),
            ('184:1', 'SEAM_EVIDENCE e2e_capture scenario=S18.client status=CAPTURED\n', ''),
        ]
        for batch, evidence, cause in cases:
            with self.subTest(batch=batch, cause=cause), tempfile.TemporaryDirectory() as tmp:
                log = Path(tmp) / 'node.log'
                log.write_text(evidence)
                result = subprocess.run(
                    [sys.executable, str(HERE / 'client_replay.py'), '--validate', str(log)],
                    env={**os.environ, 'OTERYN_E2E_ROW_BATCH': batch},
                    capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, int(bool(cause)), result.stderr)
                if cause:
                    self.assertIn(f'cause={cause}', result.stdout)
                self.assertEqual(result.stderr, '')

    def test_rows_only_run_rejects_a_verdict_outside_its_batch(self):
        selected = 'SEAM_EVIDENCE e2e_all scenario=C03.full status=PASS\n'
        excluded = 'SEAM_EVIDENCE e2e_all scenario=S18.client status=PASS\n'
        for group, evidence, rejected in (
            ('rows', selected + excluded, True),
            ('rows', selected, False),
            ('', selected + excluded, False),
        ):
            with self.subTest(group=group, rejected=rejected), tempfile.TemporaryDirectory() as tmp:
                log = Path(tmp) / 'node.log'
                log.write_text(evidence)
                result = subprocess.run(
                    [sys.executable, str(HERE / 'client_replay.py'), '--validate', str(log)],
                    env={**os.environ, 'OTERYN_E2E_ROW_BATCH': '1:1', 'NODE_BOOT_E2E_ONLY': group},
                    capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, int(rejected), result.stderr)
                self.assertEqual(
                    'cause=unexpected-verdict scenario=S18.client' in result.stdout, rejected)

    def test_world_seam_stage_rejects_invalid_batch_and_missing_verdict(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            (work / 'vars').touch()
            stage_test = textwrap.dedent('''\
                set -euo pipefail
                declare -a ORDER
                declare -A STATUS
                VARS="$WORK/vars"
                node_log="$WORK/node.log"
                failed_node_log="$WORK/failed-node.log"
                NODE_BOOT_WORLD=1
                NODE_BOOT_SPELLS=0
                evidence() { :; }
                start_runtime_diagnostics() { :; }
                stop_runtime_diagnostics() { :; }
                pg_observability_dump() { :; }
                ''')
            stage_test += '\n'.join(function(name) for name in (
                'stage_rows', 'known_rows', 'node_boot_row_selection', 'w19a_rows', 'save_failed_node_log', 'stage'))
            stage_test += '\nstage seam_stages -- true\nprintf "STAGE_STATUS=%s\\n" "${STATUS[seam_stages]}"\n'
            for batch, cause in (
                ('0:0', 'empty-batch'),
                ('invalid', 'malformed-batch'),
                ('1:1', 'missing-verdict scenario=C03.full'),
            ):
                with self.subTest(batch=batch):
                    result = bash(stage_test, env={
                        'WORK': tmp, 'GAME_SOURCE': str(HERE.parents[2]),
                        'NODE_BOOT_E2E_ONLY': 'rows', 'OTERYN_E2E_ROW_BATCH': batch,
                    })
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn(f'NODE_BOOT_ROW_BATCH=FAIL cause={cause}', result.stdout)
                    self.assertIn('STAGE_STATUS=FAIL(row batch)', result.stdout)

            for group, status in (
                ('', 'FAIL(row batch)'), ('core', 'FAIL(group rows)'), ('npc_sweep', 'PASS'),
            ):
                with self.subTest(group=group):
                    result = bash('unset OTERYN_E2E_ROW_BATCH\n' + stage_test, env={
                        'WORK': tmp, 'GAME_SOURCE': str(HERE.parents[2]),
                        'NODE_BOOT_E2E_ONLY': group,
                    })
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertIn(f'STAGE_STATUS={status}', result.stdout)

    def test_direct_node_boot_result_requires_the_selected_clients_replay(self):
        cases = [
            ('missing capture', '184:1', 'S18.client', False, 'pass', False, 0),
            ('missing replay verdict', '184:1', 'S18.client', True, 'none', False, 1),
            ('replay failure', '184:1', 'S18.client', True, 'fail', False, 1),
            ('different replay', '184:1', 'S18.client', True, 'wrong', False, 1),
            ('replay success', '184:1', 'S18.client', True, 'pass', True, 1),
            ('server only', '1:1', 'C03.full', False, 'fail', True, 0),
            ('empty batch', '0:0', '', False, 'pass', False, 0),
            ('no server verdict', '184:1', '', True, 'pass', False, 0),
        ]
        # Run the production stage and final result handling with server and Cargo fixtures.
        script = textwrap.dedent('''\
            set -Eeuo pipefail
            declare -a ORDER
            declare -A STATUS
            VARS="$WORK/vars"
            node_log="$WORK/node.log"
            failed_node_log="$WORK/failed-node.log"
            NODE_BOOT_WORLD=1
            NODE_BOOT_SPELLS=0
            NODE_BOOT_D150_LEGACY=0
            NODE_BOOT_UNPRIVILEGED=1
            BASE="$WORK/deploy"
            result=NODE_BOOT_FAIL
            NODE_PID=""
            PG_CONTAINER=fixture
            evidence() { :; }
            stop_pg_sampler() { :; }
            start_runtime_diagnostics() { :; }
            stop_runtime_diagnostics() { :; }
            pg_observability_dump() { :; }
            compose() { :; }
            docker() { :; }
            server() {
              if [[ "$CAPTURE" == yes && -n "${E2E_ALL_CAPTURE_DIR:-}" ]]; then
                for file in s18-say.bin s18-whisper.bin s18-expected.txt; do
                  printf fresh > "$E2E_ALL_CAPTURE_DIR/$file"
                done
              fi
              if [[ -n "$ROW" ]]; then
                printf 'SEAM_EVIDENCE e2e_all scenario=%s status=PASS\\n' "$ROW"
              fi
            }
            ''')
        script += '\n'.join(function(name) for name in (
            'stage_rows', 'known_rows', 'node_boot_row_selection', 'w19a_rows', 'save_failed_node_log', 'stage', 'cleanup'))
        script += '\ntrap cleanup EXIT\nstage seam_stages -- server\n'
        script += RUN_TEXT[RUN_TEXT.index('echo "NODE_BOOT_STAGES"'):]

        for label, batch, row, capture, replay, passed, calls in cases:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp, 'work')
                work.mkdir()
                (work / 'vars').touch()
                external = Path(tmp, 'external')
                external.mkdir()
                for name in ('s18-say.bin', 's18-whisper.bin', 's18-expected.txt'):
                    (external / name).write_text('stale')
                cargo = Path(tmp, 'cargo')
                cargo.write_text(textwrap.dedent('''\
                    #!/bin/bash
                    set -euo pipefail
                    printf 'replay\\n' >> "${0}.calls"
                    [[ "$(cat "$E2E_ALL_CAPTURE_DIR/s18-say.bin")" == fresh ]]
                    case "$REPLAY" in
                      fail) exit 1 ;;
                      none) exit 0 ;;
                      wrong) test=some_other_row ;;
                      pass) test=e2e_s18_say_and_whisper_echo_replay ;;
                    esac
                    printf 'test tests::%s ... ok\\n' "$test"
                    echo 'test result: ok. 1 passed; 0 failed; 0 ignored'
                    '''))
                cargo.chmod(0o700)
                result = bash(script, env={
                    'WORK': str(work), 'GAME_SOURCE': str(HERE.parents[2]),
                    'NODE_BOOT_E2E_ONLY': 'rows', 'OTERYN_E2E_ROW_BATCH': batch,
                    'ROW': row, 'CAPTURE': 'yes' if capture else 'no', 'REPLAY': replay,
                    'CARGO': str(cargo), 'E2E_ALL_CAPTURE_DIR': str(external),
                })
                self.assertEqual(result.returncode, int(not passed), result.stdout + result.stderr)
                self.assertIn(f'NODE_BOOT_RESULT=NODE_BOOT_{"PASS" if passed else "FAIL"}',
                              result.stdout)
                call_log = Path(tmp, 'cargo.calls')
                self.assertEqual(call_log.read_text().count('replay') if call_log.exists() else 0,
                                 calls)
                if capture:
                    self.assertEqual((external / 's18-say.bin').read_text(), 'fresh')

    def test_c20b_replay_distinguishes_empty_inventory_from_missing_capture(self):
        replay = load('client_replay')
        inventory = 'c20b-inventory.bin'
        expected = 'c20b-expected.txt'
        with tempfile.TemporaryDirectory() as directory:
            captures = Path(directory)
            (captures / expected).write_text('revision=7\nbackpack=0\nentries=0\nequipment=0\n')

            def cause():
                return replay.replay_cause(
                    'C20b', None, None, {inventory, expected}, captures, None, None,
                )

            self.assertEqual(cause(), 'capture-missing')
            (captures / inventory).touch()
            self.assertEqual(cause(), 'replay-not-run')
            (captures / expected).write_bytes(b'')
            self.assertEqual(cause(), 'capture-missing')

    def test_client_replay_verdicts(self):
        cases = [
            (False, 0, 1, 'PASS', 'FAIL cause=capture-missing', False),
            ('symlink', 0, 1, 'PASS', 'FAIL cause=capture-missing', False),
            ('hardlink', 0, 1, 'PASS', 'FAIL cause=capture-missing', False),
            (True, 0, 0, 'PASS', 'FAIL cause=replay-not-run', True),
            (True, 1, 0, 'PASS', 'FAIL cause=replay-failed', True),
            (True, 0, 2, 'PASS', 'FAIL cause=replay-failed', True),
            (True, 0, 1, None, 'FAIL cause=replay-not-run', False),
            (True, 0, 1, 'FAIL', 'FAIL cause=server-failed', True),
            (True, 0, 1, 'CAPTURED', 'PASS', True),
            (True, 0, 1, 'PASS', 'PASS', True),
        ]
        for capture, exit_code, count, server, verdict, called in cases:
            with self.subTest(capture=capture, exit_code=exit_code, count=count, server=server):
                with tempfile.TemporaryDirectory() as tmp:
                    work = Path(tmp)
                    captures = work / 'captures'
                    captures.mkdir()
                    (captures / 'n07d-stale-for-s18.bin').write_bytes(b'unrelated')
                    (captures / 's18-say.bin').write_bytes(b'fresh')
                    if capture:
                        for name in ('s18-whisper.bin', 's18-expected.txt'):
                            (captures / name).write_bytes(b'fresh')
                    if capture in ('symlink', 'hardlink'):
                        stale = work / 'old-say.bin'
                        stale.write_bytes(b'previous run')
                        staged = captures / 's18-say.bin'
                        staged.unlink()
                        if capture == 'symlink':
                            staged.symlink_to(stale)
                        else:
                            staged.hardlink_to(stale)
                    log = work / 'node.log'
                    kind = 'e2e_capture' if server == 'CAPTURED' else 'e2e_all'
                    log.write_text(
                        f'SEAM_EVIDENCE {kind} scenario=S18.client status={server}\n'
                        if server else ''
                    )
                    cargo = work / 'cargo'
                    cargo.write_text(
                        '#!/bin/bash\n'
                        'printf "%s\\n" "$E2E_ALL_CAPTURE_DIR" "$*" >> "${0}.calls"\n'
                        'echo "test tests::e2e_s18::e2e_s18_say_and_whisper_echo_replay ... ok"\n'
                        f'echo "test result: ok. {count} passed; 0 failed; 0 ignored"\n'
                        f'exit {exit_code}\n'
                    )
                    cargo.chmod(0o700)
                    result = subprocess.run(
                        [sys.executable, str(HERE / 'client_replay.py'), str(log)],
                        env={**os.environ, 'E2E_ALL_CAPTURE_DIR': str(captures),
                             'CARGO': str(cargo), 'OTERYN_E2E_ROW_BATCH': '184:1'},
                        capture_output=True, text=True,
                    )
                    self.assertEqual(result.returncode, int(verdict != 'PASS'), result.stderr)
                    *tail, reported = result.stdout.strip().splitlines()
                    self.assertEqual(reported,
                                     'SEAM_EVIDENCE e2e_all scenario=S18.client '
                                     f'replay=e2e_s18_say_and_whisper_echo_replay status={verdict}')
                    # A replay that failed shows its own output; no line of it reads as a verdict.
                    shown = called and verdict in (
                        'FAIL cause=replay-not-run', 'FAIL cause=replay-failed')
                    self.assertEqual(bool(tail), shown)
                    self.assertTrue(all(line.lstrip().startswith('replay| ') for line in tail), tail)
                    if called:
                        kept = work / 'replay-node-S18-e2e_s18_say_and_whisper_echo_replay.log'
                        self.assertIn('test result: ok.', kept.read_text())
                    calls = work / 'cargo.calls'
                    self.assertEqual(calls.exists(), called)
                    if called:
                        self.assertEqual(calls.read_text().splitlines(), [
                            str(captures),
                            'test --locked -p oteryn-session --lib '
                            'e2e_s18_say_and_whisper_echo_replay -- --nocapture',
                        ])

    def test_c03_requires_this_runs_named_live_replay(self):
        replay = load("client_replay")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            capture = root / ("c03-" + "0" * 32)
            capture.mkdir()
            report = capture.with_suffix(".replay.log")
            report.write_text(
                f"running 1 test\nC03_LIVE_REPLAY {capture.name}\n"
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 12 filtered out\n"
            )
            log = root / "node.log"
            proof = f"SEAM_EVIDENCE C03_NAMED_REPLAY passed=1 capture={capture} replay_log={report}\n"
            log.write_text(proof)
            self.assertTrue(replay.c03_named_replay_matches(root, log))
            log.write_text(proof * 2)
            self.assertFalse(replay.c03_named_replay_matches(root, log))
            log.write_text(proof.replace(str(capture), str(root / "other" / capture.name)))
            self.assertFalse(replay.c03_named_replay_matches(root, log))

    def test_registered_client_replays_resolve_to_their_named_test(self):
        # capture_replays.txt names each client row's replay; C04 is not named after its file.
        spec = importlib.util.spec_from_file_location('client_replay_under_test', HERE / 'client_replay.py')
        replay = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(replay)
        targets = replay.replay_targets()
        registered = [
            line.split()
            for line in (HERE.parent / 'e2e_all/capture_replays.txt').read_text().splitlines()
            if line.strip() and not line.startswith('#')
        ]
        rows = {}
        for row, test in registered:
            if row.endswith('.client'):
                rows.setdefault(row, []).append(test)
        self.assertEqual(targets['S19.full'], [('e2e_s19_observer_typing_replay', [
            ('oteryn-game-server', targets['S19.full'][0][1][0][1])])])
        self.assertEqual(rows['C04.client'], ['replays_c04_server_cooldowns_and_refusals'])
        self.assertEqual(len(rows['N02.client']), 2)
        for row, tests in rows.items():
            with self.subTest(row=row):
                resolved = targets.get(row, [])
                self.assertEqual([test for test, _ in resolved], tests)
                for test, found in resolved:
                    self.assertEqual(len(found), 1, test)
                    self.assertTrue(found[0][0].startswith('oteryn-'))

    def test_a_replay_in_a_window_crate_is_built_with_its_window_feature(self):
        # Without the feature the crate is empty on Linux and the replay runs zero tests.
        replay = load('client_replay')
        with patch.dict(os.environ, clear=False):
            os.environ.pop('NODE_BOOT_LIBTEST', None)
            for row, features in (('S11.client', ['--features', 'bevy-shell']), ('N03.client', [])):
                with self.subTest(row=row):
                    [(test, [(package, _)])] = replay.replay_targets()[row]
                    command, _ = replay.replay_command(package, test)
                    self.assertEqual(command[4:], [package, *features, '--lib', test, '--', '--nocapture'])

    def test_every_selected_client_row_has_exactly_one_replay_definition(self):
        # The registry test covers the listed rows; this one starts from the rows a run selects.
        replay = load('client_replay')
        targets = replay.replay_targets()
        selected, _ = replay.selected_rows('all')
        client = {row for row in selected if row.endswith('.client')}
        self.assertGreater(len(client), 100)
        for row in sorted(client):
            with self.subTest(row=row):
                if row in replay.INLINE_REPLAYS:
                    self.assertNotIn(row, targets)
                    name = row.split('.')[0].lower()
                    source = (replay.PHASES / f'client_row_{name}.rs').read_text()
                    if replay.INLINE_REPLAYS[row] == 'live_map':
                        # The row reads the doors from the live client's map and says so.
                        self.assertRegex(source, r'\bexpect_map_pose\(')
                        self.assertIn(f'{name.upper()}_LIVE_MAP door-poses PASS', source)
                        continue
                    # The row itself feeds its captured bytes to the client before it passes.
                    self.assertRegex(source, r'\breplay\(&\[')
                    continue
                self.assertTrue(targets.get(row), 'no registered replay')
                for test, found in targets[row]:
                    self.assertEqual(len(found), 1, test)

    def run_replay(self, tmp, batch, evidence, replay_output='', captures=(), validate=False):
        """client_replay.py over one log, with a cargo and a library test binary that print a replay."""
        work = Path(tmp)
        directory = work / 'captures'
        directory.mkdir(exist_ok=True)
        for name in captures:
            (directory / name).write_bytes(b'fresh')
        log = work / 'node.log'
        log.write_text(evidence)
        binary = work / 'runner'
        binary.write_text('#!/bin/bash\nprintf "%s|%s\\n" "$PWD" "$*" >> "$0.calls"\n'
                          f'cat <<"OUTPUT"\n{replay_output}\nOUTPUT\n')
        binary.chmod(0o700)
        arguments = [sys.executable, str(HERE / 'client_replay.py')]
        result = subprocess.run(
            [*arguments, *(['--validate'] if validate else []), str(log)],
            env={**os.environ, 'E2E_ALL_CAPTURE_DIR': str(directory), 'CARGO': str(binary),
                 'NODE_BOOT_LIBTEST': str(binary), 'OTERYN_E2E_ROW_BATCH': batch},
            capture_output=True, text=True,
        )
        calls = work / 'runner.calls'
        return result, calls.read_text().splitlines() if calls.exists() else []

    def row_batch(self, scenario):
        """The one-row batch of a registered scenario."""
        replay = load('client_replay')
        for index in range(400):
            selected, _ = replay.selected_rows(f'{index}:1')
            if selected == {scenario}:
                return f'{index}:1'
        self.fail(f'{scenario} is not a registered row')

    def test_a_row_the_server_did_not_capture_names_the_servers_reason(self):
        for status, verdict, code in (
            ('MISSING-SERVER evidence=source:a.rs:1', 'FAIL cause=server-missing-server', 1),
            ('SKIPPED evidence=content:none', 'SKIPPED cause=server-skipped', 0),
        ):
            with self.subTest(status=status), tempfile.TemporaryDirectory() as tmp:
                result, calls = self.run_replay(
                    tmp, self.row_batch('I11.client'),
                    f'SEAM_EVIDENCE e2e_all scenario=I11.client status={status}\n')
                self.assertEqual(result.returncode, code, result.stdout + result.stderr)
                self.assertRegex(result.stdout.strip(), rf'replay=\w+ status={verdict}$')
                self.assertEqual(calls, [])

    def test_a_door_row_passes_only_with_its_live_map_proof(self):
        verdict = 'SEAM_EVIDENCE e2e_all scenario=M05.client status=PASS\n'
        proof = 'SEAM_EVIDENCE M05_LIVE_MAP door-poses PASS\n'
        for log, status, code in (
            (proof + verdict, 'PASS', 0),
            (verdict, 'FAIL cause=live-map-missing', 1),
            (proof * 2 + verdict, 'FAIL cause=live-map-missing', 1),
            (proof + verdict.replace('PASS', 'FAIL'), 'FAIL cause=server-failed', 1),
        ):
            with self.subTest(log=log), tempfile.TemporaryDirectory() as tmp:
                result, calls = self.run_replay(tmp, self.row_batch('M05.client'), log)
                self.assertEqual(result.returncode, code, result.stdout + result.stderr)
                self.assertRegex(result.stdout.strip(), rf'replay=live_map status={status}$')
                self.assertEqual(calls, [])

    def test_the_server_library_replays_its_own_observer_row(self):
        replay = load('client_replay')
        test, found = replay.replay_targets()['S19.full'][0]
        passed = (f'test qualification::{test} ... ok\n'
                  'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out')
        marker = 'QUALIFICATION_REPLAY_HEAD=' + 'a' * 40 + '\n'
        evidence = 'SEAM_EVIDENCE e2e_all scenario=S19.full status=PASS\n'
        captures = sorted(found[0][1]) or ['s19-capture.bin']
        # The test passes without a capture directory; only its marker proves that it replayed.
        for output, verdict in ((marker + passed, 'PASS'), (passed, 'FAIL cause=replay-not-run')):
            with self.subTest(verdict=verdict), tempfile.TemporaryDirectory() as tmp:
                result, calls = self.run_replay(
                    tmp, self.row_batch('S19.full'), evidence, output, captures)
                self.assertTrue(result.stdout.strip().endswith(f'status={verdict}'), result.stdout)
                self.assertEqual(calls, [f'{HERE.parents[2] / "apps/game-server"}|{test} --nocapture'])

    def test_a_skip_without_an_accepted_reason_fails_the_batch(self):
        batch = self.row_batch('S18.client')
        for scenario, status, accepted in (
            ('S18.client', 'SKIPPED seconds=0.000 evidence=content:none', False),
            ('S18.client', 'CAPTURED', True),
        ):
            kind = 'e2e_capture' if status == 'CAPTURED' else 'e2e_all'
            with self.subTest(status=status), tempfile.TemporaryDirectory() as tmp:
                result, _ = self.run_replay(
                    tmp, batch, f'SEAM_EVIDENCE {kind} scenario={scenario} status={status}\n',
                    validate=True)
                self.assertEqual(result.returncode, int(not accepted), result.stdout)
                self.assertEqual('cause=unaccepted-skip scenario=S18.client' in result.stdout,
                                 not accepted)

    def test_a_failed_dispatch_capture_fails_only_its_own_row(self):
        output = ('test tests::e2e_s18::e2e_s18_say_and_whisper_echo_replay ... ok\n'
                  'test result: ok. 1 passed; 0 failed; 0 ignored')
        for row, failed in (('s18', True), ('s16a', False)):
            with self.subTest(row=row), tempfile.TemporaryDirectory() as tmp:
                result, calls = self.run_replay(
                    tmp, '184:1',
                    f'SEAM_EVIDENCE {row}_dispatch_capture status=FAIL seconds=3\n'
                    'SEAM_EVIDENCE e2e_capture scenario=S18.client status=CAPTURED\n',
                    output, ('s18-say.bin', 's18-whisper.bin', 's18-expected.txt'))
                verdict = 'FAIL cause=dispatch-capture-failed' if failed else 'PASS'
                self.assertTrue(result.stdout.strip().endswith(f'status={verdict}'), result.stdout)
                self.assertEqual(result.returncode, int(failed))
                self.assertEqual(len(calls), int(not failed))

    def test_a_hung_replay_ends_with_its_own_cause(self):
        replay = load('client_replay')
        limit = replay.REPLAY_SECONDS
        for code, seconds, cause in (
            (124, limit, 'replay-timeout'),
            (137, limit + 10, 'replay-timeout'),
            (137, 40, 'replay-killed'),
        ):
            with self.subTest(code=code, seconds=seconds):
                result = subprocess.CompletedProcess([], code, stdout='Compiling\n')
                self.assertEqual(replay.replay_output_cause('e2e_x', result, seconds), cause)

    def test_a_group_run_reports_every_declared_row_and_no_unexplained_skip(self):
        def verdict(row, status='PASS', evidence=''):
            return f'SEAM_EVIDENCE e2e_all scenario={row} status={status} seconds=1.000{evidence}\n'

        cases = [
            ('f7clock', verdict('W20a.full', 'FAIL'), ''),
            ('f7clock', '', 'cause=missing-group-row scenario=W20a.full'),
            ('f7clock', '  replay| ' + verdict('W20a.full'),
             'cause=missing-group-row scenario=W20a.full'),
            ('f7clock, p16', verdict('W20a.full'), 'cause=missing-group-row scenario=P16.full'),
            ('f7clock', verdict('W20a.full', 'SKIPPED', ' evidence=content:none'),
             'cause=unaccepted-skip scenario=W20a.full'),
            ('', verdict('W20a.full'), 'cause=missing-group-row scenario=MP01.full'),
            ('rows', '', ''),
        ]
        for groups, evidence, cause in cases:
            with self.subTest(groups=groups, cause=cause), tempfile.TemporaryDirectory() as tmp:
                log = Path(tmp) / 'node.log'
                log.write_text(evidence)
                result = subprocess.run(
                    [sys.executable, str(HERE / 'client_replay.py'), '--validate-groups', str(log)],
                    env={**os.environ, 'NODE_BOOT_E2E_ONLY': groups},
                    capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, int(bool(cause)), result.stdout + result.stderr)
                self.assertIn(cause, result.stdout)

    def test_summary_counts_client_replay_verdict_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / 'node.log'
            log.write_text(
                'SEAM_EVIDENCE e2e_all scenario=S18.client status=PASS seconds=1.000\n'
                'SEAM_EVIDENCE e2e_all scenario=S18.client replay=e2e_s18 status=FAIL cause=replay-not-run\n'
                'SEAM_EVIDENCE e2e_capture scenario=N07d.client status=CAPTURED\n'
                'SEAM_EVIDENCE e2e_all scenario=N07d.client replay=e2e_n07d status=PASS\n'
                'SEAM_EVIDENCE e2e_all scenario=G33.full status=SKIPPED seconds=0 evidence=content:closed\n'
                'SEAM_EVIDENCE e2e_all scenario=P04.client replay=e2e_p04 status=FAIL cause=replay-timeout\n'
                'NODE_BOOT_RESULT=NODE_BOOT_PASS\n'
            )
            result = subprocess.run(
                ['bash', str(HERE / 'cloud_run.sh'), '--summarize', str(log), 'rows'],
                capture_output=True, text=True, check=True,
            )
            self.assertEqual(result.stdout.splitlines(), [
                'CLOUD_RUN group=rows result=NODE_BOOT_FAIL seconds=0',
                'ROWS-BEGIN', 'S18.client|FAIL|replay-not-run', 'N07d.client|PASS|',
                'G33|SKIPPED|content:closed', 'P04.client|FAIL|replay-timeout', 'ROWS-END',
            ])

    def test_summary_uses_full_row_verdicts_and_limits_filtered_diagnostics(self):
        result = subprocess.run(
            ['bash', str(HERE / 'cloud_run.sh'), '--summarize',
             str(HERE / 'cloud_run_fixture.log'), 'core'],
            capture_output=True, text=True, check=True,
        )
        self.assertEqual(result.stderr, '')
        self.assertEqual(result.stdout, textwrap.dedent('''\
            CLOUD_RUN group=core result=NODE_BOOT_FAIL seconds=0
            ROWS-BEGIN
            P16|PASS|
            P17|FAIL|precondition
            CS.rat|FAIL|expected-loot
            ROWS-END
            SEAM_EVIDENCE E2EF1_GAP row=P17 expected rat route
            Error: P17 timed out
            P17 refusal: fixture unavailable
            DIAG P17 attempt=1
            DIAG P17 attempt=2
            DIAG P17 attempt=3
            DIAG CS.rat expected loot from fixture
            '''))


class FailureSummaryTests(unittest.TestCase):
    summary = load('failure_summary')

    def test_rows_group_by_root_then_gap_then_evidence(self):
        lines = [
            'SEAM_EVIDENCE E2EF6_CHECK S16a release FAIL assertion-not-completed cause=precondition root=S16a/fixture-1-released',
            'SEAM_EVIDENCE e2e_all scenario=S16a.full status=FAIL seconds=160.006 cause=precondition root=S16a/fixture-1-released',
            'SEAM_EVIDENCE e2e_all scenario=C20a.full status=FAIL seconds=0 cause=blocked-by root=S16a/fixture-1-released',
            'SEAM_EVIDENCE e2e_all scenario=C20b.full status=FAIL seconds=0 cause=blocked-by root=S16a/fixture-1-released',
            'SEAM_EVIDENCE E2EF6_GAP C19a expected backpack for 01934f10-7c00-7000-8000-000000000001 password=x',
            'SEAM_EVIDENCE e2e_all scenario=C19a.full status=FAIL seconds=6.766',
            'SEAM_EVIDENCE E2EF6_GAP P16 rat route: transport I/O failed: see https://docs.rs/x#eof',
            'SEAM_EVIDENCE E2EF1_GAP row=P17 rat route: transport I/O failed: see https://docs.rs/x#eof',
            'SEAM_EVIDENCE e2e_all scenario=P16.full status=FAIL seconds=131.2',
            'SEAM_EVIDENCE e2e_all scenario=P17.full status=FAIL seconds=12',
            'SEAM_EVIDENCE e2e_all scenario=M01.full status=FAIL seconds=0 evidence=journey-aborted:apps/x.rs',
            'SEAM_EVIDENCE e2e_all scenario=M01.turn-result status=PASS seconds=0.807',
            'SEAM_EVIDENCE e2e_all scenario=W20a.full status=FAIL seconds=1',
        ]
        output = self.summary.summarize(lines)
        self.assertEqual(output, [
            'NODE_BOOT_ROOT_CAUSES failed_rows=8 roots=5',
            'NODE_BOOT_ROOT_CAUSE root=S16a/fixture-1-released cause=precondition rows=3 blocked=2 first=S16a members=S16a,C20a,C20b',
            'NODE_BOOT_ROOT_CAUSE gap="rat route: transport I/O failed: see <url>" cause=unclassified rows=2 blocked=0 first=P16 members=P16,P17',
            'NODE_BOOT_ROOT_CAUSE gap="<redacted>" cause=unclassified rows=1 blocked=0 first=C19a members=C19a',
            'NODE_BOOT_ROOT_CAUSE evidence=journey-aborted cause=unclassified rows=1 blocked=0 first=M01 members=M01',
            'NODE_BOOT_ROOT_CAUSE no-cause-recorded cause=unclassified rows=1 blocked=0 first=W20a members=W20a',
        ])

    def test_output_is_bounded_and_appended_to_the_step_summary(self):
        lines = [f'SEAM_EVIDENCE e2e_all scenario=R{index}.full status=FAIL seconds=1 cause=assertion root=R{index}/check'
                 for index in range(30)]
        with tempfile.TemporaryDirectory() as temp:
            log = Path(temp, 'stage-seam_stages.log')
            log.write_text('\n'.join(lines) + '\n')
            summary = Path(temp, 'summary.md')
            summary.write_text('existing\n')
            result = subprocess.run(['python3', str(HERE / 'failure_summary.py'), str(log),
                                     str(Path(temp, 'stage-missing.log')), '--summary', str(summary)],
                                    capture_output=True, text=True, check=True)
            output = result.stdout.splitlines()
            self.assertEqual(len(output), 10)
            self.assertEqual(output[0], 'NODE_BOOT_ROOT_CAUSES failed_rows=30 roots=30')
            self.assertEqual(output[-1], 'NODE_BOOT_ROOT_CAUSE more_roots=22 rows=22')
            self.assertTrue(summary.read_text().startswith('existing\n### Node boot failed rows by root cause'))
        self.assertEqual(self.summary.summarize(['SEAM_EVIDENCE e2e_all scenario=A.full status=PASS']),
                         ['NODE_BOOT_ROOT_CAUSES failed_rows=0'])

    def test_run_sh_prints_the_summary_before_the_stage_table(self):
        self.assertRegex(RUN_TEXT, r'failure_summary\.py" "\$WORK"/stage-\*\.log \\\n'
                                   r'  \$\{GITHUB_STEP_SUMMARY:\+--summary "\$GITHUB_STEP_SUMMARY"\} \|\| true\n'
                                   r'echo "NODE_BOOT_STAGES"')


NODE_LOG = '''\
oteryn-game-server ts=1000 level=info module=durability event=holder_window window_ms=10000 held_ms=4200 passes=12 refused=3
oteryn-game-server ts=1000 level=info module=durability event=holder_usage caller=crates/a.rs:1:1 passes=2 held_ms=4000 refused=0
DURABILITY_PASS_SLOW caller=crates/b.rs:33:14 held_ms=1822 deadline_exceeded=false
oteryn-game-server ts=5000 level=info module=gameplay_transport event=transport_close trace=01a1c6d7-05b6-72ea outcome=admitted_then_logged_out served=true ms=3000
oteryn-game-server ts=5100 level=warn module=gameplay_transport event=admission_refused code=12 account_id=01934f10-7c00-7000-8000-000000000001 error="secret text"
oteryn-game-server ts=5200 level=info module=x event=unrelated value=1
not a log line
'''
PG_ACTIVITY = '''\
PG_ACTIVITY ts=2000 pid=140 user=nb_runtime state=idle_in_transaction wait=Client.ClientRead xact_start_ms=1500 xact_ms=500 state_ms=10 blocked_by=- query_id=1 query=LOCK TABLE a
PG_ACTIVITY ts=4000 pid=140 user=nb_runtime state=active wait=Lock.relation xact_start_ms=1500 xact_ms=2500 state_ms=10 blocked_by=132 query_id=2 query=UPDATE a SET v=$1
PG_ACTIVITY ts=4000 pid=150 user=nb_runtime state=active wait=-.- xact_start_ms=3600 xact_ms=400 state_ms=400 blocked_by=- query_id=- query=-
PG_ACTIVITY_UNAVAILABLE ts=6000
'''


class TimelineTests(unittest.TestCase):
    timeline = load('timeline')

    def test_node_log_and_pg_samples_become_chrome_trace_events(self):
        trace = self.timeline.convert(NODE_LOG.splitlines(), PG_ACTIVITY.splitlines())
        events = trace['traceEvents']
        by_name = {event['name']: event for event in events}
        self.assertEqual(by_name['holder_window'], {'name': 'holder_window', 'ph': 'C', 'ts': 1_000_000,
                                                    'pid': 1, 'args': {'held_ms': 4200, 'passes': 12, 'refused': 3}})
        slow = by_name['durability_pass_slow crates/b.rs:33:14']
        self.assertEqual((slow['ph'], slow['ts'], slow['dur'], slow['args']['approx_ts']),
                         ('X', 1_000_000 - 1_822_000, 1_822_000, 'true'))
        self.assertEqual(by_name['holder_usage crates/a.rs:1:1']['ph'], 'i')
        close = by_name['connection admitted_then_logged_out']
        self.assertEqual((close['ts'], close['dur'], close['tid']), (2_000_000, 3_000_000, 'connection 01a1c6d7'))
        refused = by_name['admission_refused']
        self.assertEqual((refused['tid'], refused['args']), ('admission', {'level': 'warn', 'module': 'gameplay_transport', 'code': '12'}))
        self.assertNotIn('unrelated', by_name)
        blocked = by_name['xact blocked']
        self.assertEqual((blocked['tid'], blocked['ts'], blocked['dur']), ('postgres pid 140', 1_500_000, 2_500_000))
        self.assertEqual(blocked['args']['waits'], 'Client.ClientRead Lock.relation')
        self.assertEqual(blocked['args']['blocked_by'], '132')
        self.assertEqual(blocked['args']['queries'], 'LOCK TABLE a | UPDATE a SET v=$1')
        self.assertEqual(by_name['xact']['tid'], 'postgres pid 150')
        self.assertEqual([event['ts'] for event in events], sorted(event['ts'] for event in events))
        text = json.dumps(trace)
        self.assertNotIn('01934f10', text)
        self.assertNotIn('secret', text)

    def test_command_line_writes_json(self):
        with tempfile.TemporaryDirectory() as temp:
            node = Path(temp, 'node.log')
            node.write_text(NODE_LOG)
            out = Path(temp, 'trace.json')
            result = subprocess.run(['python3', str(HERE / 'timeline.py'), '--node-log', str(node), '--out', str(out)],
                                    capture_output=True, text=True, check=True)
            self.assertIn('NODE_BOOT_TIMELINE events=5', result.stdout)
            self.assertEqual(len(json.loads(out.read_text())['traceEvents']), 5)
