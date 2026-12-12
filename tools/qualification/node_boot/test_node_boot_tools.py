#!/usr/bin/env python3
"""Tests for the node boot knobs, stack reuse, PostgreSQL observability, failure summary and timeline."""
from pathlib import Path
import atexit
import importlib.util
import json
import os
import re
import shlex
import socket
import stat
import subprocess
import sys
import tempfile
import textwrap
import time
import tomllib
import unittest

HERE = Path(__file__).resolve().parent


def select_script(path):
    script = path.resolve()
    # Resolve directory aliases, but never silently turn a saved copy into the runner.
    parent = path.parent.resolve()
    reserved = (HERE, HERE.parents[2])
    if path.absolute() == HERE / 'run.sh' and script == HERE / 'run.sh':
        return script
    if parent in reserved or script.parent in reserved:
        raise ValueError('Save a baseline outside the runner root and node_boot directory')
    return script


RUN_SH = select_script(Path(os.environ.get('NODE_BOOT_RUN_SH', HERE / 'run.sh')))
RUN_TEXT = RUN_SH.read_text()
BOOT_DIR = Path('tools/qualification/node_boot')
RUN_ROOT = RUN_SH.parents[3] if RUN_SH.parent.parts[-3:] == BOOT_DIR.parts else None


def fixture_root():
    """Give whole-script and fragment tests the same GAME_SOURCE."""
    if RUN_ROOT is not None:
        return RUN_ROOT

    # A standalone script takes node_boot files from its siblings, plus checkout
    # inputs from adjacent subtrees. Never fill gaps from the runner's checkout.
    scratch = tempfile.TemporaryDirectory(prefix='node-boot-baseline-')
    atexit.register(scratch.cleanup)
    root = Path(scratch.name).resolve()
    (root / BOOT_DIR).parent.mkdir(parents=True)
    (root / BOOT_DIR).symlink_to(RUN_SH.parent, target_is_directory=True)
    # The stubbed preflight only reads the manifest. Staging and builds require
    # a real checkout and are deliberately outside the loose-script harness.
    (root / 'content').mkdir()
    manifest = Path('content/spells.manifest.json')
    if (RUN_SH.parent / manifest).is_file():
        (root / manifest).write_bytes((RUN_SH.parent / manifest).read_bytes())
    for subtree in ('apps', 'crates', 'content/world', 'tools/qualification/game_platform'):
        (root / subtree).symlink_to(RUN_SH.parent / subtree, target_is_directory=True)
    return root


FIXTURE_ROOT = fixture_root()
WORLD_ENV = {'GAME_SOURCE': str(FIXTURE_ROOT)}


def load(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f'{name}.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def section(start, end):
    """The run.sh text from the line starting with `start` up to the line starting with `end`."""
    found = re.search(rf'(?ms)^{re.escape(start)}.*?(?=^{re.escape(end)})', RUN_TEXT)
    return found.group(0) if found else 'echo SECTION_MISSING; exit 99\n'


def function(name):
    found = re.search(rf'(?ms)^{name}\(\).*?^}}', RUN_TEXT)
    return found.group(0) if found else f'{name}() {{ echo FUNCTION_MISSING; return 99; }}'


def bash(script, env=None, cwd=None):
    base = {key: value for key, value in os.environ.items()
            if not key.startswith(('NODE_BOOT_', 'GITHUB_')) and key != 'CI'}
    base.update(env or {})
    return subprocess.run(['bash', '-c', script], capture_output=True, text=True, env=base,
                          cwd=cwd, timeout=60, check=False)


KNOBS = section('# Local parallel stacks', 'GAME_SOURCE=')


class ClassARowWiringTests(unittest.TestCase):
    phases = Path(os.environ.get(
        'NODE_BOOT_ROW_SOURCE',
        FIXTURE_ROOT / 'apps/game-server/src/qualification/client_phases',
    ))

    def test_p19_optional_capture_preserves_live_proof(self):
        row = (self.phases / 'client_row_p19.rs').read_text()
        self.assertNotIn('required("E2E_ALL_CAPTURE_DIR")', row)
        self.assertIn('if let Some(capture) = capture.as_deref()', row)
        self.assertLess(row.index('if first.0 != Some(stacks)'), row.index('p19_capture_files'))
        self.assertIn('P19 fresh admission did not resume', row)

    def test_i10_without_capture_still_enters_and_checks_all_refusals(self):
        row = (self.phases / 'client_row_i10.rs').read_text()
        self.assertNotIn('let Some(directory) = std::env::var_os', row)
        self.assertIn('journey(clients, directory.as_deref().map(Path::new))', row)
        self.assertGreaterEqual(row.count('Refusal::NotInHouse'), 2)
        self.assertIn('Refusal::Stale', row)
        self.assertIn('enter_house(clients).await?', row)

    def test_c16c_reloads_the_provisioned_character(self):
        row = (self.phases / 'client_row_c16c.rs').read_text()
        self.assertRegex(row, r'connect_character\(clients, 0xd5, C16C_CHARACTER\)')
        self.assertRegex(row, r'provision_profile\(\s*client,\s*clients,\s*C16C_CHARACTER,')

    def test_w10_death_receipt_is_queried_for_the_admitted_character(self):
        row = (self.phases / 'client_row_w10.rs').read_text()
        self.assertRegex(row, r'connect_character\(clients, 0x06, W10_CHARACTER\)')
        self.assertRegex(row, r'committed_hunt_death\(\s*client,\s*clients,'
                              r'\s*Some\(clients.characters\[W10_CHARACTER\]\)')

    def test_p19_census_uses_the_qualification_operator_path(self):
        row = (self.phases / 'client_row_p19.rs').read_text()
        census = row.split('async fn census(', 1)[1].split('fn log_census', 1)[0]
        self.assertRegex(census, r'request_fixture_control\(session, "--inspect-forge", None\)')
        self.assertNotIn('UnixStream', census)

    def test_c16c_then_w10_routes_to_distinct_bootstrapped_characters(self):
        world = (self.phases / 'world.rs').read_text()
        indices = {
            row: list(re.findall(rf'const {row}_CHARACTER: usize = (\d+);', world))
            for row in ('C16C', 'W10')
        }
        self.assertTrue(all(len(index) == 1 for index in indices.values()), indices)
        self.assertNotEqual(indices['C16C'], indices['W10'])
        fixtures = (self.phases.parents[1] / 'qualification.rs').read_text()
        packet_accounts = fixtures.split('let packet_accounts =', 1)[1].split('])', 1)[0]
        accounts = re.findall(r'required\("(NODE_BOOT_\w+_ACCOUNT_ID)"\)', packet_accounts)
        for row in ('C16C', 'W10'):
            self.assertEqual(accounts[int(indices[row][0])], f'NODE_BOOT_{row}_ACCOUNT_ID')
        self.assertLess(world.index('client_row_c16c::run_packet'),
                        world.index('client_row_w10::run_packet'))
        self.assertIn('clients.characters[C16C_CHARACTER]',
                      (self.phases / 'client_row_c16c.rs').read_text())
        for row in ('client_row_w10.rs', 'full_row_w10.rs'):
            self.assertIn(', W10_CHARACTER)', (self.phases / row).read_text())
        self.assertIn('"$LIGHT_ACCOUNT_ID" "$W10_ACCOUNT_ID" "$C16C_ACCOUNT_ID" "$G17_ACCOUNT" "$G01_ACCOUNT")', RUN_TEXT)
        self.assertIn('NODE_BOOT_W10_ACCOUNT_ID=$W10_ACCOUNT_ID', RUN_TEXT)

class KnobTests(unittest.TestCase):
    def test_world_node_launch_passes_pinned_npc_catalogue(self):
        with tempfile.TemporaryDirectory() as temporary:
            base = Path(temporary)
            node = base / 'bin' / 'oteryn-game-server'
            node.parent.mkdir()
            node.write_text('#!/bin/bash\nprintf "%s\\n" "$@" >&2\n')
            node.chmod(0o755)
            digest = 'a' * 64
            result = bash(function('launch_node') + '''
                set -Eeuo pipefail
                as_service=()
                NODE_GAMEPLAY_ENV=()
                NODE_NPC_ARGS=(--npc-data-project "$BASE/npc-data/content/world" --npc-data-sha256 "$NPC_DIGEST")
                launch_node pid "$BASE/node.toml" "$BASE/node.log"
                wait "$pid"
            ''', {'BASE': temporary, 'NODE_BOOT_UNPRIVILEGED': '0', 'NPC_DIGEST': digest})
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((base / 'node.log').read_text().splitlines(), [
                'serve', '--config', str(base / 'node.toml'),
                '--npc-data-project', str(base / 'npc-data' / 'content' / 'world'),
                '--npc-data-sha256', digest,
            ])

    def preflight_bin(self, temporary):
        bin_dir = Path(temporary, 'bin')
        bin_dir.mkdir()
        for program in ('docker', 'python3', 'node', 'openssl', 'cargo', 'psql', 'setsid', 'timeout'):
            (bin_dir / program).symlink_to('/bin/true')
        for program in ('bash', 'dirname', 'realpath'):
            (bin_dir / program).symlink_to(f'/bin/{program}')
        git = bin_dir / 'git'
        git.write_text(textwrap.dedent(f'''\
            #!/bin/sh
            case "$1" in
              rev-parse) printf "%s\\n" {shlex.quote(str(FIXTURE_ROOT))} ;;
              -C) [ -n "${{PREFLIGHT_PLATFORM_PIN:-}}" ] || exit 1
                  printf "%s\\n" "$PREFLIGHT_PLATFORM_PIN" ;;
              *) exit 1 ;;
            esac
            '''))
        git.chmod(0o755)
        return bin_dir

    def test_runner_preflight_without_sudo_requires_explicit_opt_in(self):
        with tempfile.TemporaryDirectory() as temporary:
            bin_dir = self.preflight_bin(temporary)
            env = {'PATH': str(bin_dir), 'NODE_BOOT_WORLD': '0',
                   'PLATFORM_SOURCE': str(Path(temporary, 'missing-platform'))}
            for opt_in, expected in (
                ({}, 'NODE_BOOT_RESULT=BLOCKED reason=missing_binary_sudo'),
                ({'NODE_BOOT_UNPRIVILEGED': '0'}, 'NODE_BOOT_RESULT=BLOCKED reason=missing_binary_sudo'),
                ({'NODE_BOOT_UNPRIVILEGED': '1'},
                 'NODE_BOOT_RESULT=BLOCKED reason=exact_platform_checkout_missing mode=unprivileged'),
                ({'NODE_BOOT_UNPRIVILEGED': '1', 'NODE_BOOT_LIFECYCLE': 'game_platform'},
                 'NODE_BOOT_RESULT=BLOCKED reason=unprivileged_requires_qualification_spawn mode=unprivileged'),
                ({'NODE_BOOT_UNPRIVILEGED': '1', 'NODE_BOOT_KEEP_STACK': '1'},
                 'NODE_BOOT_RESULT=BLOCKED reason=unprivileged_requires_disposable_stack mode=unprivileged'),
            ):
                with self.subTest(opt_in=opt_in):
                    result = bash(f'exec /bin/bash {shlex.quote(str(RUN_SH))}', env | opt_in, FIXTURE_ROOT)
                    self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                    self.assertEqual(result.stdout.strip(), expected)

    def test_unprivileged_runner_refuses_foreign_work_ancestor_before_spell_build(self):
        lifecycle = FIXTURE_ROOT / 'tools/qualification/game_platform/lifecycle.sh'
        pin = re.search(r'^readonly GAME_PLATFORM_SHA=([a-f0-9]{40})$', lifecycle.read_text(), re.M)
        self.assertIsNotNone(pin)
        with tempfile.TemporaryDirectory() as temporary:
            bin_dir = self.preflight_bin(temporary)
            parent = Path(temporary, 'foreign').resolve()
            work = parent / 'owned'
            work.mkdir(parents=True)
            stat_tool = bin_dir / 'stat'
            stat_tool.write_text(f'#!/bin/sh\nif [ "$4" = "$FOREIGN_WORK_ANCESTOR" ]; then\n'
                                 f'  echo {os.geteuid() + 1}\nelse\n  echo 0\nfi\n')
            stat_tool.chmod(0o755)
            cargo = bin_dir / 'cargo'
            cargo.unlink()
            cargo.write_text('#!/bin/sh\necho UNEXPECTED_BUILD\nexit 91\n')
            cargo.chmod(0o755)
            env = {'PATH': str(bin_dir), 'NODE_BOOT_UNPRIVILEGED': '1',
                   'NODE_BOOT_SPELLS': '1', 'NODE_BOOT_WORLD': '0',
                   'RUNNER_TEMP': str(work), 'FOREIGN_WORK_ANCESTOR': str(parent),
                   'PREFLIGHT_PLATFORM_PIN': pin[1]}
            result = bash(f'exec /bin/bash {shlex.quote(str(RUN_SH))}', env, FIXTURE_ROOT)
            self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
            self.assertEqual(result.stdout.strip(),
                             'NODE_BOOT_RESULT=BLOCKED reason=unprivileged_work_ancestor_not_owned mode=unprivileged')

    def knobs(self, **env):
        script = 'set -Eeuo pipefail\n' + KNOBS + 'printf "%s|%s|%s|%s" "$SERVICE_USER" "$BASE" "$NODE_BOOT_KEEP_STACK" "$NODE_BOOT_REUSE_STACK"\n'
        return bash(script, env)

    def test_defaults_are_the_ci_values(self):
        result = self.knobs()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout, 'oteryn-node-boot|/srv/oteryn-node-boot|0|0')
        self.assertIn('WP5_PROJECT="${NODE_BOOT_PROJECT:-nodeboot${GITHUB_RUN_ID:-local}${GITHUB_RUN_ATTEMPT:-1}}"', RUN_TEXT)
        self.assertIn('PG_PORT="${NODE_BOOT_PG_PORT:-15433}"', RUN_TEXT)
        self.assertIn('WP5_PORT="${NODE_BOOT_PLATFORM_PORT:-18463}"', RUN_TEXT)

    def test_pvp_override_cannot_alias_another_listener(self):
        for port in ('15433', '18463'):
            result = self.knobs(NODE_BOOT_PVP_GAME_PORT=port)
            self.assertEqual(result.returncode, 2, result.stdout + result.stderr)

    def test_pvp_auto_port_is_allocated_by_the_real_listener(self):
        script = 'set -Eeuo pipefail\n' + KNOBS + 'printf "%s" "$PVP_GAME_PORT"\n'
        result = bash(script, {'NODE_BOOT_GAME_PORT': '65535'})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout, '0')

    def test_pvp_port_can_override_an_unusable_adjacent_port(self):
        script = 'set -Eeuo pipefail\n' + KNOBS + 'printf "%s" "$PVP_GAME_PORT"\n'
        result = bash(script, {'NODE_BOOT_GAME_PORT': '65535', 'NODE_BOOT_PVP_GAME_PORT': '17191'})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout, '17191')

    def test_pvp_port_allocation_leaves_an_occupied_adjacent_listener_untouched(self):
        script = 'set -Eeuo pipefail\n' + KNOBS + 'printf "%s" "$PVP_GAME_PORT"\n'
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            listener.listen()
            adjacent = listener.getsockname()[1]
            result = bash(script, {'NODE_BOOT_GAME_PORT': str(adjacent - 1)})
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout, '0')

    def test_pvp_boot_reads_the_structured_listener_event(self):
        for requested in ('0', '17191'):
            for trace in ('', ' trace=01a1eafe-2553'):
                with self.subTest(requested=requested, trace=trace), tempfile.TemporaryDirectory() as work:
                    Path(work, 'pvp-node.log').write_text(
                        f'oteryn-game-server ts=1 level=info module=node event=listener_bound{trace} '
                        'detail="address=127.0.0.1:17191"\n'
                    )
                    script = ('set -Eeuo pipefail\n'
                              'fail() { echo "$*" >&2; return 1; }\n'
                              'remember() { printf "%s=%s" "$1" "$2"; }\n'
                              'local() { :; }\n'
                              + section('  local bound_address', '  local epoch_result'))
                    result = bash(script, {'WORK': work, 'PVP_GAME_PORT': requested})
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout, 'PVP_GAME_PORT=17191')

    def test_parallel_stack_overrides_are_accepted(self):
        with tempfile.TemporaryDirectory() as temp:
            temp = os.path.realpath(temp)
            result = self.knobs(NODE_BOOT_SERVICE_USER='oteryn-node-boot-s3', NODE_BOOT_BASE=f'{temp}/nb3',
                                TMPDIR=temp, NODE_BOOT_PROJECT='nbf3', NODE_BOOT_PG_PORT='15443',
                                NODE_BOOT_PLATFORM_PORT='18473', NODE_BOOT_GAME_PORT='17191')
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout, f'oteryn-node-boot-s3|{temp}/nb3|0|0')
        self.assertEqual(self.knobs(NODE_BOOT_BASE='/srv/nb3').returncode, 0)

    def test_unsafe_overrides_block_before_any_privileged_command(self):
        cases = {
            'base_outside_srv_or_tmpdir': [{'NODE_BOOT_BASE': '/etc'}, {'NODE_BOOT_BASE': '/srv'},
                                           {'NODE_BOOT_BASE': '/srv/'}, {'NODE_BOOT_BASE': '/srv/../etc'},
                                           {'NODE_BOOT_BASE': '/tmp', 'TMPDIR': '/tmp'},
                                           {'NODE_BOOT_BASE': '/home/x', 'TMPDIR': '/'},
                                           {'NODE_BOOT_BASE': 'srv/x'}],
            'invalid_service_user': [{'NODE_BOOT_SERVICE_USER': 'root'},
                                     {'NODE_BOOT_SERVICE_USER': 'oteryn-node-boot-$(id)'}],
            'invalid_project': [{'NODE_BOOT_PROJECT': 'Bad Project'}, {'NODE_BOOT_PROJECT': ''}],
            'invalid_port_node_boot_pg_port': [{'NODE_BOOT_PG_PORT': '80'}, {'NODE_BOOT_PG_PORT': '70000'},
                                               {'NODE_BOOT_PG_PORT': '1544x'}],
            'invalid_port_node_boot_game_port': [{'NODE_BOOT_GAME_PORT': ''}],
            'stack_reuse_is_local_only': [{'NODE_BOOT_KEEP_STACK': '1', 'CI': 'true'},
                                          {'NODE_BOOT_REUSE_STACK': '1', 'GITHUB_ACTIONS': 'true'},
                                          {'NODE_BOOT_REUSE_STACK': 'teardown', 'CI': 'true'}],
            'invalid_stack_reuse_mode': [{'NODE_BOOT_REUSE_STACK': '2'},
                                         {'NODE_BOOT_KEEP_STACK': '1', 'NODE_BOOT_REUSE_STACK': '1'}],
        }
        for reason, envs in cases.items():
            for env in envs:
                with self.subTest(reason=reason, env=env):
                    result = self.knobs(**env)
                    self.assertEqual(result.returncode, 2, result.stdout)
                    self.assertEqual(result.stdout.strip(), f'NODE_BOOT_RESULT=BLOCKED reason={reason}')


class WorldFixtureTests(unittest.TestCase):
    def test_all_groups_disable_the_unprovisioned_world_event_exporter(self):
        with tempfile.TemporaryDirectory() as work:
            pin = Path(work, 'pin.json')
            pin.write_text(json.dumps(dict.fromkeys(
                ('digest', 'project_format_version', 'world_schema_version', 'content_revision'),
                'fixture',
            )))
            setup = '''
install_owned() { :; }
game_platform_config() { :; }
PG_PORT=15433
WP5_PORT=18463
DESCRIPTOR_INSTALLED_AT=1
NODE_REQUIRED_CAPABILITIES=[]
'''
            result = bash(setup + function('write_node_config')
                          + '\nwrite_node_config launch.json\n',
                          {'WORK': work, 'BASE': work, 'PIN': str(pin),
                           'NODE_BOOT_WORLD': '1', 'NODE_BOOT_LIFECYCLE': 'native_reference'})
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            config = tomllib.loads(Path(work, 'node.toml').read_text())
            self.assertIs(config['platform']['world_event_outcomes']['enabled'], False)

    def test_spell_manifest_initializes_world_epoch_without_a_bundle(self):
        expected_sql = RUN_SH.with_name('world_epoch.sql').read_text().strip()
        self.assertTrue(expected_sql)
        assignment = function('node_complete_assignment')
        epoch_setup = assignment.split('|| fail "content activation rows"\n', 1)[1].split(
            '  local control_socket_mode=', 1
        )[0]
        setup = r'''set -Eeuo pipefail
fail() { echo "$*"; return 1; }
evidence() { echo "$*"; }
psql_admin() { cat > epoch.sql; printf 't\nf\n'; }
NODE_BOOT_WORLD=0
NODE_BOOT_SPELLS=1
WORLD_ID=01934f10-7c02-7001-805b-3b1122334401
CHANNEL_ID=01934f10-7c03-7001-805b-3b1122334401
MAP_REVISION=map-s3b-1
'''
        with tempfile.TemporaryDirectory() as work:
            script = setup + 'initialize_entry_epoch() {\n' + epoch_setup + '}\ninitialize_entry_epoch\n'
            result = bash(script, {'GAME_SOURCE': str(FIXTURE_ROOT)}, cwd=work)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn('world_epoch=0 source=control_initializer bundle=none', result.stdout)
            sql = Path(work, 'epoch.sql').read_text()
            self.assertIn(expected_sql, sql)
            self.assertEqual(sql.count("NULL, 'map-s3b-1');"), 2, sql)

    def test_only_the_disposable_town_profile_selects_the_m03_portal(self):
        compile_world = section('  evidence "world_profile=', '  PIN="$WORK/world.json"')
        setup = r'''set -Eeuo pipefail
evidence() { :; }
compile_bundle() { printf '%s\n' "$1"; }
WORLD_COMPILER=(compile_bundle)
GAME_SOURCE=/fixture/game
WORLD_REGIONS=126,125
WORK=.
'''
        for profile, command in [('town', 'compile-town-qualification'), ('quests', 'compile-regions')]:
            with self.subTest(profile=profile), tempfile.TemporaryDirectory() as work:
                result = bash(setup + compile_world, {'NODE_BOOT_WORLD_PROFILE': profile}, cwd=work)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(Path(work, 'world-compile.json').read_text().strip(), command)

    def test_w11_probe_is_wired_to_the_prebuilt_test_before_live_entry(self):
        diagnostic = function('w11_route_diagnostic')
        qualified = re.search(r'local route_test=([a-z0-9_:]+)', diagnostic)
        self.assertIsNotNone(qualified)
        rust = FIXTURE_ROOT / 'apps/game-server/src/qualification/client_phases/full_row_w11_journey.rs'
        self.assertIn(f"fn {qualified[1].split('::')[-1]}()", rust.read_text())
        call = RUN_TEXT.index('\n  w11_route_diagnostic\n')
        self.assertLess(RUN_TEXT.index('install_owned root:root -m 0644 "$PIN" "$BASE/world/world.json"'), call)
        self.assertLess(call, RUN_TEXT.index('stage "$seam_stage_name" character_bootstrap -- seam_stages'))
        self.assertIn('"${test_command[@]}"', function('seam_stages'))

    def test_w11_route_diagnostic_requires_an_executed_route(self):
        script = 'set -eu\n' + function('w11_route_diagnostic') + r'''
evidence() { echo "$*"; }
BASE=/fixture
WORLD_DIGEST=expected
timeout() {
    shift 3
    [[ "$1" == libtest && "$2" == qualification::client_world::full_row_w11::live::route_tests::w11_compiled_route_from_town_to_first_npc &&
        "$3 $4 $5" == '--ignored --exact --nocapture' &&
        "$NODE_BOOT_WORLD_BUNDLE" == /fixture/world/world.otbundle &&
        "$NODE_BOOT_WORLD_PIN" == /fixture/world/world.json ]] || return 99
    echo "$PROBE_OUTPUT"
    return "$PROBE_EXIT"
}
w11_route_diagnostic
'''
        marker = 'W11 reached oteryn:npc.flickering_soul talk range at destination in 40 steps'
        passed = 'test result: ok. 1 passed; 0 failed; 0 ignored; 4 filtered out'
        success = f'{marker}\n{passed}'
        for rows, executable, output, code, result in [
            ('22', 'libtest', success, 0, 'reached'),
            ('22', 'libtest', passed, 0, 'unproven'),
            ('22', 'libtest', marker, 0, 'unproven'),
            ('22', 'libtest', success, 124, 'unproven'),
            ('', 'libtest', success, 0, None),
            ('22', '', success, 0, None),
        ]:
            with self.subTest(rows=rows, executable=executable, output=output, code=code):
                run = bash(script, {
                    'w11_rows': rows, 'NODE_BOOT_LIBTEST': executable,
                    'NODE_BOOT_SPELL_MANIFEST_REL': 'content/spells.manifest.json',
                    'PROBE_OUTPUT': output, 'PROBE_EXIT': str(code),
                })
                self.assertEqual(run.returncode, 0, run.stderr)
                if result is None:
                    self.assertEqual(run.stdout, '')
                else:
                    self.assertTrue(run.stdout.endswith(
                        f'w11_compiled_route={result} digest=expected exit={code}\n'
                    ), run.stdout)

        alternate = bash(script, {
            'w11_rows': 'W11.full', 'NODE_BOOT_LIBTEST': 'libtest',
            'NODE_BOOT_SPELL_MANIFEST_REL': 'alternative/manifest.json',
            'PROBE_OUTPUT': success, 'PROBE_EXIT': '0',
        })
        self.assertEqual(alternate.returncode, 0, alternate.stderr)
        self.assertEqual(
            alternate.stdout.strip(),
            'w11_compiled_route=unproven digest=expected reason=alternate_spell_manifest',
        )

    def test_w11_covers_all_five_soul_war_hunt_destination_regions(self):
        # The scripted entrances in soul_war_world.rs are not static world teleports.
        # This checks inclusion only. Each arrival still needs usable ground in the bundle.
        source = FIXTURE_ROOT / 'crates/gameplay/dispatch/src/gameplay_transport/soul_war_world.rs'
        routes = re.findall(
            r'Some\(\[(336(?:15|18|21|24|27)),\s*31422,\s*10\]\)\s*=>\s*'
            r'(?:Entrance::Hunt\()?\[(\d+),\s*(\d+),\s*(\d+)\]',
            source.read_text(),
        )
        self.assertCountEqual([int(x) for x, *_ in routes], [33615, 33618, 33621, 33624, 33627])
        self.assert_w11_profiles_cover({(int(x) // 256, int(y) // 256) for _, x, y, _ in routes})

    def assert_w11_profiles_cover(self, required_regions):
        script = 'set -Eeuo pipefail\n' + ReuseTests.WORLD_SELECTION + 'echo "$WORLD_REGIONS"\n'
        for profile in ('town', 'quests'):
            with self.subTest(profile=profile):
                result = bash(script, {
                    **WORLD_ENV,
                    'NODE_BOOT_WORLD_PROFILE': profile,
                    'NODE_BOOT_WORLD': '1',
                    'NODE_BOOT_SPELLS': '0',
                    'NODE_BOOT_E2E_ONLY': 'rows',
                    'OTERYN_E2E_ROW_BATCH': '22:1',
                })
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                selected = {tuple(map(int, cell.split(','))) for cell in result.stdout.strip().split(';')}
                self.assertLessEqual(required_regions, selected)

    def test_w11_includes_the_vengoth_ferry_and_zarganash_return(self):
        # Both ferry contacts, their arrivals and the return from Zarganash must
        # exist in the W11 selection. This does not grant the ferry prerequisite.
        def bindings(records, field, expected):
            matches = [record for record in records if record[field] in expected]
            self.assertCountEqual([record[field] for record in matches], expected)
            return matches

        # A loose script supplies content beside run.sh. Its
        # scratch GAME_SOURCE links only the world subtree of that tree.
        content = (FIXTURE_ROOT if RUN_ROOT is not None else RUN_SH.parent) / 'content'
        placements = (
            record['declaration']
            for path in (content / 'world/npc-placements').glob('placements-*.json')
            for record in json.loads(path.read_text())['records']
        )
        contacts = bindings(placements, 'npc', {
            'oteryn:npc.julius', 'oteryn:npc.harlow', 'oteryn:npc.harlow_vengoth',
        })
        travel = json.loads((content / 'services/travel/crystal-helpers.json').read_text())
        arrivals = bindings(travel, 'key', {
            'oteryn:service.travel.harlow/vengoth',
            'oteryn:service.travel.harlow_vengoth/yalahar',
        })
        vengoth = json.loads((content / 'quests/world-callbacks/feaster-vengoth.json').read_text())
        entrances = bindings(vengoth['callbacks'], 'key', {
            'oteryn:quest-callback/feaster-vengoth-west',
            'oteryn:quest-callback/feaster-vengoth-east',
        })

        positions = [contact['cell'] for contact in contacts] + arrivals
        for entrance in entrances:
            positions.extend((entrance['selector']['position'], entrance['teleport']))

        # The static return and its landing are also checked against the map below.
        cells = {(33649, 31438), (32963, 31498)}
        cells.update((position['x'], position['y']) for position in positions)
        self.assert_w11_profiles_cover({(x // 256, y // 256) for x, y in cells})

    def test_w11_profiles_include_regions_for_flickering_soul_teleports(self):
        def cell(position):
            return position['x'], position['y'], position['floor']

        # Exact map bindings, not a connected route. Some teleports in the
        # selected regions belong to unrelated quests and cannot be chained.
        expected = {
            ((32345, 32168, 12), (33459, 31499, 13)),
            ((33426, 31741, 13), (33553, 31624, 13)),
            ((33567, 31538, 10), (33621, 31427, 10)),
            ((33649, 31438, 10), (32963, 31498, 7)),
            ((33621, 31434, 10), (33569, 31538, 10)),
        }
        transitions = set()
        transition_dir = FIXTURE_ROOT / 'content/world/transitions'
        self.assertTrue(transition_dir.is_dir(), f'missing W11 baseline transitions at {transition_dir}')
        for path in transition_dir.glob('teleports-*.json'):
            for record in json.loads(path.read_text())['records']:
                declaration = record['declaration']
                transitions.add((cell(declaration['from']), cell(declaration['to'])))

        self.assertLessEqual(expected, transitions)
        required_regions = {(x // 256, y // 256) for edge in expected for x, y, _ in edge}
        self.assert_w11_profiles_cover(required_regions)

    def test_fresh_world_has_disjoint_core_packet_mp_and_sweep_fixtures(self):
        fixtures = section('readonly ACCOUNT_ID=', 'readonly FRESH_KEY_ID=')
        fixtures += section('BOOTSTRAP_ACCOUNTS=(', 'source "$GAME_SOURCE/tools/qualification/node_boot/activation_wait.sh"')
        for w11_rows, count in (('', 15), ('W11.full', 16)):
            with self.subTest(w11_rows=w11_rows):
                result = bash(f'set -Eeuo pipefail\nNODE_BOOT_WORLD=1\nw11_rows="{w11_rows}"\n'
                              + fixtures + 'printf "%s\\n" "${BOOTSTRAP_ACCOUNTS[@]}"\n')
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                accounts = result.stdout.splitlines()
                self.assertEqual(len(accounts), count)
                self.assertEqual(len(set(accounts)), count)


class ReuseTests(unittest.TestCase):
    GUARD = re.search(r'(?ms)^if \[\[ "\$NODE_BOOT_REUSE_STACK" != 0 \]\]; then.*?^fi\n', RUN_TEXT)
    WORLD_SELECTION = section('node_boot_row_selection() {', '# A kept or reused stack')

    def run_guard(self, temp, mode, extra=''):
        guard = self.GUARD.group(0) if self.GUARD else 'echo GUARD_MISSING; exit 99\n'
        script = textwrap.dedent(f'''\
            set -Eeuo pipefail
            WORK={temp}/fresh; mkdir -p "$WORK"
            BASE={temp}/base
            NODE_BOOT_REUSE_STACK={mode}
            NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0
            NODE_BOOT_E2E_ONLY=rows
            PVP_GAME_PORT=17182; node_boot_pvp_default=17182
            PG_CONTAINER=fixture-postgres
            STACK_KEPT=0
            REUSE_STATE={temp}/state.env
            docker() {{ echo true; }}
            sudo() {{ return 0; }}
            blocked() {{ echo "NODE_BOOT_RESULT=BLOCKED reason=$1"; exit 2; }}
            {extra}
            ''') + self.WORLD_SELECTION + guard + 'printf "kept=%s work=%s pid=%s fresh=%s\\n" "$STACK_KEPT" "$WORK" "$NODE_PID" "$([[ -e ' + f'{temp}/fresh' + ' ]] && echo yes || echo no)"\n'
        return bash(script, WORLD_ENV)

    def save_state(self, temp, batch='0:15'):
        script = textwrap.dedent(f'''\
            set -Eeuo pipefail
            REUSE_STATE={temp}/state.env
            NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0; STACK_KEPT=0
            NODE_BOOT_E2E_ONLY=rows; OTERYN_E2E_ROW_BATCH={batch}
            blocked() {{ echo "NODE_BOOT_RESULT=BLOCKED reason=$1"; exit 2; }}
            PVP_GAME_PORT=17182
            WORK={temp}/kept; node_log="$WORK/node.log"; failed_node_log="$WORK/failed-node.log"
            WP5_PKI="$WORK/pki"; WP5_SCRATCH="$WORK/scratch"; WP5_PORT=18463
            WP5_DB_PASSWORD=a; WP5_DB_ROOT_PASSWORD=b; WP5_APP_KEY=c; PG_PORT=15433
            PG_ADMIN_PASSWORD=d; CONTROL_PASSWORD=e; RUNTIME_PASSWORD=f
            ADMIN_URL='postgresql://x:y@127.0.0.1:15433/oteryn_node_boot'
            FRESH_SEED_HEX=00; RECOVERY_SEED_HEX=11; MAP_REVISION=digest; NODE_PID=4242
            NODE_CLOCK_FEATURES=(--features qualification-clock)
            NODE_SPAWN_FEATURES=(--features qualification-spawn)
            NODE_GAMEPLAY_ENV=("OTERYN_NATIVE_GAMEPLAY_MANIFEST=/srv/a b/m.json")
            PG_OBS="$WORK/postgres"
            ''') + self.WORLD_SELECTION + function('save_reuse_state') + '\nsave_reuse_state\necho "kept=$STACK_KEPT"\n'
        return bash(script, WORLD_ENV)

    def test_saved_state_is_owner_only_and_restores_the_seam_inputs(self):
        with tempfile.TemporaryDirectory() as temp:
            saved = self.save_state(temp)
            self.assertEqual(saved.stdout.strip(), 'kept=1', saved.stderr)
            self.assertEqual(stat.S_IMODE(os.stat(f'{temp}/state.env').st_mode), 0o600)
            result = self.run_guard(temp, 1, 'NODE_PID=""')
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout.strip(), f'kept=1 work={temp}/kept pid=4242 fresh=no')
            arrays = bash(f'source {temp}/state.env; printf "%s|" "${{NODE_CLOCK_FEATURES[@]}}" "${{NODE_GAMEPLAY_ENV[@]}}"')
            self.assertEqual(arrays.stdout, '--features|qualification-clock|OTERYN_NATIVE_GAMEPLAY_MANIFEST=/srv/a b/m.json|')

    def test_reuse_refuses_missing_foreign_or_stopped_stacks(self):
        with tempfile.TemporaryDirectory() as temp:
            result = self.run_guard(temp, 1)
            self.assertEqual(result.stdout.strip(), 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_state_missing')
            self.save_state(temp)
            os.chmod(f'{temp}/state.env', 0o644)
            result = self.run_guard(temp, 1)
            self.assertEqual(result.stdout.strip(), 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_state_missing')
            os.chmod(f'{temp}/state.env', 0o600)
            result = self.run_guard(temp, 1, 'NODE_BOOT_GAME_PORT=17191')
            self.assertEqual(result.stdout.strip(), 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_mode_mismatch')
            result = self.run_guard(temp, 1, 'sudo() { return 1; }')
            self.assertEqual(result.stdout.strip(), 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_not_running')
            # Teardown loads the stack without keeping it, so cleanup removes it.
            result = self.run_guard(temp, 'teardown', 'sudo() { return 1; }')
            self.assertEqual(result.stdout.strip(), f'kept=0 work={temp}/kept pid=4242 fresh=no')

    def test_world_mp_requires_fresh_stack_but_can_teardown(self):
        with tempfile.TemporaryDirectory() as temp:
            self.assertEqual(self.save_state(temp).returncode, 0)
            for groups in ('', 'mp', 'rows, mp', '\u2003mp\u2003', '\u2003'):
                with self.subTest(groups=groups):
                    result = self.run_guard(temp, 1, f'export LC_ALL=C; NODE_BOOT_E2E_ONLY="{groups}"')
                    self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                    self.assertEqual(result.stdout.strip(),
                                     'NODE_BOOT_RESULT=BLOCKED reason=mp_requires_fresh_stack')
            self.assertEqual(self.run_guard(temp, 'teardown', 'NODE_BOOT_E2E_ONLY=mp').returncode, 0)

    def test_w11_reruns_require_the_same_compiled_world_regions(self):
        with tempfile.TemporaryDirectory() as temp:
            self.assertEqual(self.save_state(temp).returncode, 0)
            w11 = self.run_guard(temp, 1, 'OTERYN_E2E_ROW_BATCH=22:1')
            self.assertEqual(w11.returncode, 2, w11.stdout + w11.stderr)
            self.assertIn('reason=kept_stack_world_regions_mismatch', w11.stdout)

            self.assertEqual(self.save_state(temp, batch='22:1').returncode, 0)
            same_regions = self.run_guard(temp, 1, 'OTERYN_E2E_ROW_BATCH=22:2')
            self.assertEqual(same_regions.returncode, 0, same_regions.stdout + same_regions.stderr)
            other_profile = self.run_guard(
                temp, 1, 'OTERYN_E2E_ROW_BATCH=22:1; NODE_BOOT_WORLD_PROFILE=quests'
            )
            self.assertEqual(other_profile.returncode, 2, other_profile.stdout + other_profile.stderr)
            self.assertIn('reason=kept_stack_world_regions_mismatch', other_profile.stdout)
            self.assertEqual(self.run_guard(temp, 'teardown').returncode, 0)

    def test_rows_reuse_requires_the_kept_premium_activation(self):
        with tempfile.TemporaryDirectory() as temp:
            self.assertEqual(self.save_state(temp).returncode, 0)
            without_activation = 'sudo() { [[ "$1" != grep ]]; }'
            rows = self.run_guard(temp, 1, f"{without_activation}; OTERYN_E2E_ROW_BATCH=118:1")
            self.assertEqual(rows.returncode, 2, rows.stdout + rows.stderr)
            self.assertIn('reason=kept_stack_missing_premium_activation', rows.stdout)
            w10 = self.run_guard(temp, 1, f'{without_activation}; OTERYN_E2E_ROW_BATCH=193:1')
            self.assertEqual(w10.returncode, 0, w10.stdout + w10.stderr)
            for mode, groups in ((1, 'f6'), ('teardown', 'rows')):
                result = self.run_guard(
                    temp, mode, f'{without_activation}; NODE_BOOT_E2E_ONLY={groups}'
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(self.run_guard(temp, 1).returncode, 0)

    def test_every_premium_row_blocks_reuse_without_activation(self):
        world = (FIXTURE_ROOT / "apps/game-server/src/qualification/client_phases/world.rs").read_text()
        rows = dict((name, index) for index, name in re.findall(
            r'e2e_row_selected\((\d+)\) \{\s*(?://[^\n]+\s*)?verdict::indexed\("([^"]+)"', world,
        ))
        with tempfile.TemporaryDirectory() as temp:
            self.assertEqual(self.save_state(temp).returncode, 0)
            for row in ("E06.full", "C12.full", "S07.full", "W12.full", "S13c.full",
                        "P14.full", "S13a.client", "S13b.client", "S13c.client",
                        "W15c.full", "I07.client", "P06.full", "P20.full", "S05.full"):
                with self.subTest(row=row):
                    result = self.run_guard(
                        temp, 1, f'OTERYN_E2E_ROW_BATCH={rows[row]:0>6}:0001; sudo() {{ [[ "$1" != grep ]]; }}'
                    )
                    self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                    self.assertIn("reason=kept_stack_missing_premium_activation", result.stdout)

    def test_kept_or_reused_stack_never_reports_a_pass(self):
        self.assertIn('STATUS[stack_kept]="SKIP(shutdown and restart stages not run)"', RUN_TEXT)
        self.assertIn('result=NODE_BOOT_PARTIAL\n  exit 3', RUN_TEXT)
        self.assertIn('"$NODE_BOOT_KEEP_STACK$NODE_BOOT_REUSE_STACK" == 00 ]]; then\n  NODE_BOOT_WORLD=0 bash', RUN_TEXT)


class SeamPassThroughTests(unittest.TestCase):
    def test_seam_runs_spawn_fence_regression_with_database_url(self):
        seam = function('seam_stages')
        self.assertIn('OTERYN_TEST_POSTGRES_ADMIN_URL="$ADMIN_URL"', seam)
        self.assertIn('qualification_spawn_transaction_returns_pool_and_bounds_backend', seam)

    def test_seam_rejects_an_exact_filter_that_matches_zero_tests(self):
        with tempfile.TemporaryDirectory() as temp:
            fake = Path(temp, 'cargo')
            fake.write_text("#!/bin/sh\necho 'test result: ok. 0 passed; 0 failed; 0 ignored;'\n")
            fake.chmod(0o755)
            script = """
                set -Eeuo pipefail
                ADMIN_URL=fixture
                NODE_BOOT_SPELLS=0; NODE_BOOT_WORLD=0; NODE_GAMEPLAY_ENV=()
                NODE_CLOCK_FEATURES=(); NODE_SPAWN_FEATURES=()
                BASE=/srv/x; WP5_PKI=/x; WORLD_ID=w; CHANNEL_ID=c; WP5_PORT=1
                ACCOUNT_ID=a; SECOND_ACCOUNT_ID=b; FRESH_KEY_ID=f; FRESH_SEED_HEX=s
                RECOVERY_KEY_ID=r; RECOVERY_SEED_HEX=t
                sleep() { :; }
            """ + function('seam_stages') + '\nseam_stages\n'
            result = bash(script, env={'PATH': f'{temp}:{os.environ["PATH"]}'})
        self.assertEqual(result.returncode, 1)
        self.assertIn('did not execute exactly one passing test', result.stderr)

    def test_seam_stage_passes_harness_knobs_only_when_set(self):
        with tempfile.TemporaryDirectory() as temp:
            fake = Path(temp, 'cargo')
            fake.write_text('#!/bin/sh\ncase "$*" in *qualification_spawn_transaction*) echo "test result: ok. 1 passed; 0 failed; 0 ignored;"; exit 0;; esac\nenv | grep -E "^NODE_BOOT_(E2E_ONLY|NO_FAILFAST|NO_PROGRESS_S)=" | sort\n')
            fake.chmod(0o755)
            script = textwrap.dedent(f'''\
                set -Eeuo pipefail
                PATH={temp}:$PATH
                sleep() {{ :; }}
                NODE_BOOT_SPELLS=0; NODE_BOOT_WORLD=0; NODE_GAMEPLAY_ENV=(); NODE_CLOCK_FEATURES=(); NODE_SPAWN_FEATURES=()
                BASE=/srv/x; WP5_PKI=/x; ADMIN_URL=u; WORLD_ID=w; CHANNEL_ID=c; WP5_PORT=1
                ACCOUNT_ID=a; SECOND_ACCOUNT_ID=b; FRESH_KEY_ID=f; FRESH_SEED_HEX=s
                RECOVERY_KEY_ID=r; RECOVERY_SEED_HEX=t
                NODE_BOOT_E2E_ONLY=f6,core; NODE_BOOT_NO_PROGRESS_S=75
                ''') + function('seam_stages') + '\nseam_stages\n'
            result = bash(script)
            self.assertEqual(result.stdout, 'test result: ok. 1 passed; 0 failed; 0 ignored;\nNODE_BOOT_E2E_ONLY=f6,core\nNODE_BOOT_NO_PROGRESS_S=75\n',
                             result.stderr)


class StageDumpTests(unittest.TestCase):
    def run_stage(self, command):
        with tempfile.TemporaryDirectory() as temp:
            script = textwrap.dedent(f'''\
                set -Eeuo pipefail
                WORK={temp}; VARS={temp}/vars; : > "$VARS"; node_log={temp}/node.log
                failed_node_log={temp}/failed-node.log; PG_OBS={temp}/postgres
                NODE_BOOT_WORLD=0; NODE_BOOT_SPELLS=0; ACTIVE_STAGE=setup
                RUNTIME_DIAGNOSTICS_PID=""; PG_SAMPLER_PID=4242; PG_CONTAINER=x
                declare -A STATUS=(); ORDER=()
                evidence() {{ :; }}; psql_admin() {{ :; }}; docker() {{ :; }}; compose() {{ :; }}
                durability_report_lines() {{ cat; }}; sleep() {{ :; }}
                start_runtime_diagnostics() {{ :; }}; stop_runtime_diagnostics() {{ :; }}
                pg_observe() {{ echo "PG_OBSERVE $*"; }}
                ''') + function('pg_observability_dump') + '\n' + function('stage') + f'\nstage sample -- {command}\n'
            return bash(script).stdout

    def test_each_stage_end_dumps_postgres_and_a_failed_stage_is_verbose(self):
        passed = self.run_stage('true')
        self.assertIn('PG_OBSERVE dump --stage sample --dir ', passed)
        self.assertNotIn('--verbose', passed)
        failed = self.run_stage('false')
        self.assertRegex(failed, r'PG_OBSERVE dump --stage sample --dir \S+ --activity \S+activity.log --verbose')


class NodeSignalTests(unittest.TestCase):
    def test_signal_requires_matching_process_birth_time(self):
        signal_node = load('signal_node').signal_node
        with tempfile.TemporaryDirectory() as work:
            child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(60)'])
            try:
                record = Path(work, str(child.pid))
                fields = Path(f'/proc/{child.pid}/stat').read_text().rsplit(') ', 1)[1].split()
                record.write_text(str(int(fields[19]) + 1))
                self.assertEqual(signal_node(record, 15), 1)
                self.assertIsNone(child.poll())
                record.write_text(fields[19])
                self.assertEqual(signal_node(record, 15), 0)
                self.assertEqual(child.wait(timeout=5), -15)
                self.assertEqual(signal_node(record, 0), 1)
            finally:
                child.kill()
                child.wait()


class PgSamplerLifecycleTests(unittest.TestCase):
    """stop_pg_sampler must end the sampler itself and leave the run's stdout closed (NBHANG-1)."""

    def test_stop_reaches_the_sampler_and_the_run_pipe_reaches_eof(self):
        with tempfile.TemporaryDirectory() as tmp:
            tools = Path(tmp, 'src/tools/qualification/node_boot')
            tools.mkdir(parents=True)
            pid_file = Path(tmp, 'sampler.pid')
            # Polls forever like the real sampler when PostgreSQL is gone; stops only on SIGTERM.
            tools.joinpath('pg_observe.py').write_text(textwrap.dedent(f'''\
                import os, signal, sys, time
                open({str(pid_file)!r}, 'w').write(str(os.getpid()))
                signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
                while True:
                    print('PG_ACTIVITY sample', flush=True)
                    time.sleep(0.05)
                '''))
            script = textwrap.dedent(f'''\
                set -Eeuo pipefail
                GAME_SOURCE={tmp}/src PG_OBS={tmp}/obs PG_CONTAINER=none PG_SAMPLER_PID=""
                ''') + function('pg_observe') + '\n' + function('start_pg_sampler') + '\n' + function('stop_pg_sampler') + textwrap.dedent('''
                start_pg_sampler
                for _ in $(seq 1 100); do [[ -s "$PID_FILE" ]] && break; sleep 0.05; done
                stop_pg_sampler
                echo STOPPED
                ''')
            env = {key: value for key, value in os.environ.items()
                   if not key.startswith(('NODE_BOOT_', 'GITHUB_')) and key != 'CI'}
            env['PID_FILE'] = str(pid_file)
            # Like the workflow's `run.sh | tee`: the reader returns only at EOF on the pipe.
            done = subprocess.run(['bash', '-c', f'( {script} ) | cat'], capture_output=True, text=True,
                                  env=env, timeout=20, check=False)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn('STOPPED', done.stdout)
            self.assertNotIn('PG_ACTIVITY', done.stdout)
            sampler = int(pid_file.read_text())
            for _ in range(100):
                try:
                    os.kill(sampler, 0)
                except ProcessLookupError:
                    break
                time.sleep(0.05)
            else:
                os.kill(sampler, 9)
                self.fail('the sampler outlived stop_pg_sampler')


SERVER_LOG = '''\
2026-11-10 20:16:30.000 UTC [101] nb_runtime LOG:  connection authorized: user=nb_runtime
2026-11-10 20:16:31.562 UTC [140] nb_runtime LOG:  process 140 still waiting for ShareLock on transaction 769 after 200.300 ms
2026-11-10 20:16:31.562 UTC [140] nb_runtime DETAIL:  Process holding the lock: 132. Wait queue: 140.
2026-11-10 20:16:31.562 UTC [140] nb_runtime CONTEXT:  while updating tuple (0,1) in relation "game_characters"
2026-11-10 20:16:31.562 UTC [140] nb_runtime STATEMENT:  UPDATE game_characters SET name='Leaky Name'
\t  WHERE character_id = '01934f10-7c00-7000-8000-000000000001' AND revision = 41
2026-11-10 20:16:32.000 UTC [150] nb_runtime LOG:  duration: 812.004 ms  execute sqlx_s_3: SELECT * FROM t WHERE v = $1
2026-11-10 20:16:32.000 UTC [150] nb_runtime DETAIL:  Parameters: $1 = 'parameter-value-leak'
2026-11-10 20:16:33.000 UTC [77] oteryn_node_boot_admin LOG:  duration: 900.1 ms  statement: CREATE ROLE nb_runtime LOGIN PASSWORD 'pw-leak'
2026-11-10 20:16:34.000 UTC [160] nb_runtime ERROR:  deadlock detected
2026-11-10 20:16:34.000 UTC [160] nb_runtime DETAIL:  Process 160 waits for ShareLock on transaction 9; blocked by process 170.
\tProcess 170 waits for ShareLock on transaction 8; blocked by process 160.
\tProcess 160: UPDATE a SET v = 'deadlock-literal'
2026-11-10 20:16:34.000 UTC [160] nb_runtime HINT:  See server log for query details.
2026-11-10 20:16:34.000 UTC [160] nb_runtime STATEMENT:  UPDATE a SET v = 'deadlock-literal'
2026-11-10 20:16:35.000 UTC [180] nb_runtime LOG:  checkpoint complete
'''
LEAKS = ('Leaky', '01934f10', 'parameter-value-leak', 'pw-leak', 'deadlock-literal', 'password', '41')


class PgObserveTests(unittest.TestCase):
    pg = load('pg_observe')

    def test_redact_sql_keeps_shape_and_drops_values(self):
        redact = self.pg.redact_sql
        self.assertEqual(redact("SELECT a FROM t1 WHERE b = 'x''y' AND c = 42 AND d = $1 AND e = E'z'"),
                         "SELECT a FROM t1 WHERE b = '?' AND c = ? AND d = $1 AND e = '?'")
        self.assertEqual(redact('SELECT $q$body$q$, 1.5e3'), 'SELECT $$?$$, ?')
        self.assertEqual(redact("ALTER ROLE r PASSWORD 'pw'"), '<redacted>')
        self.assertEqual(redact('postgres://u:p@h/db'), '<redacted>')
        self.assertEqual(redact("WHERE id = '01934f10-7c00-7000-8000-000000000001"), "WHERE id = '?")
        self.assertEqual(redact('id = 01934f10-7c00-7000-8000-000000000001'), 'id = <uuid>')
        self.assertLessEqual(len(redact('SELECT ' + 'x, ' * 200)), 200)

    def test_server_log_filter_keeps_redacted_lock_deadlock_and_slow_records(self):
        kept = self.pg.filter_server_log(SERVER_LOG.splitlines())
        text = '\n'.join(kept)
        for leak in LEAKS:
            self.assertNotIn(leak, text)
        self.assertIn('[140] nb_runtime LOG: process 140 still waiting for ShareLock on transaction 769 after 200.300 ms', text)
        self.assertIn('DETAIL: Process holding the lock: 132. Wait queue: 140.', text)
        self.assertIn("STATEMENT: UPDATE game_characters SET name='?' WHERE character_id = '?' AND revision = ?", text)
        self.assertIn('LOG: duration: 812.004 ms  execute sqlx_s_3: SELECT * FROM t WHERE v = $1', text)
        self.assertIn('LOG: duration: 900.1 ms  statement: <redacted>', text)
        self.assertIn('ERROR: deadlock detected', text)
        self.assertIn('  Process 170 waits for ShareLock on transaction 8; blocked by process 160.', text)
        self.assertNotIn('connection authorized', text)
        self.assertNotIn('checkpoint', text)
        self.assertNotIn('Parameters', text)

    def test_dump_writes_stage_files_and_prints_a_bounded_summary(self):
        with tempfile.TemporaryDirectory() as temp:
            fake = Path(temp, 'bin', 'docker')
            fake.parent.mkdir()
            server_log = Path(temp, 'server.log')
            server_log.write_text(SERVER_LOG)
            fake.write_text(textwrap.dedent(f'''\
                #!/bin/sh
                if [ "$1" = logs ]; then cat {server_log} >&2; exit 0; fi
                cat > /dev/null
                echo "calls=3 total_ms=2500 mean_ms=833.3 max_ms=900 rows=3 query=UPDATE t SET v = 'stmt-leak' WHERE id = \\$1"
                '''))
            fake.chmod(0o755)
            activity = Path(temp, 'activity.log')
            activity.write_text(
                'PG_ACTIVITY ts=2000 pid=140 user=nb_runtime state=active wait=Lock.transactionid '
                'xact_start_ms=1000 xact_ms=1000 state_ms=900 blocked_by=132 query_id=7 query=UPDATE t SET v=$1\n'
                'PG_ACTIVITY ts=4000 pid=140 user=nb_runtime state=active wait=Lock.transactionid '
                'xact_start_ms=1000 xact_ms=3000 state_ms=2900 blocked_by=132 query_id=7 query=UPDATE t SET v=$1\n')
            out_dir = Path(temp, 'postgres')
            env = dict(os.environ, PATH=f'{fake.parent}:{os.environ["PATH"]}')
            command = ['python3', str(HERE / 'pg_observe.py'), 'dump', '--container', 'c', '--user', 'u',
                       '--database', 'oteryn_node_boot', '--stage', 'seam_stages', '--dir', str(out_dir),
                       '--activity', str(activity)]
            first = subprocess.run(command + ['--verbose'], capture_output=True, text=True, env=env, check=True)
            self.assertIn('NODE_BOOT_PG stage=seam_stages slow_statements=2 lock_wait_logs=1 deadlocks=1 '
                          'sampled=2 sampled_lock_waits=2 sampled_blocked=2', first.stdout)
            self.assertIn("NODE_BOOT_PG_STATEMENT calls=3 total_ms=2500 mean_ms=833.3 max_ms=900 rows=3 "
                          "query=UPDATE t SET v = '?' WHERE id = $1", first.stdout)
            self.assertIn('NODE_BOOT_PG_ACTIVITY ts=4000 pid=140', first.stdout)
            self.assertLess(len(first.stdout.splitlines()), 50)
            for leak in LEAKS + ('stmt-leak',):
                self.assertNotIn(leak, first.stdout)
                for path in out_dir.iterdir():
                    self.assertNotIn(leak, path.read_text())
            self.assertTrue((out_dir / 'statements-seam_stages.txt').exists())
            # The next stage reads only what is new since the previous dump.
            second = subprocess.run(command[:-4] + ['--stage', 'graceful_shutdown', '--dir', str(out_dir),
                                                    '--activity', str(activity)],
                                    capture_output=True, text=True, env=env, check=True)
            self.assertEqual(second.stdout.strip(), 'NODE_BOOT_PG stage=graceful_shutdown slow_statements=0 '
                             'lock_wait_logs=0 deadlocks=0 sampled=0 sampled_lock_waits=0 sampled_blocked=0')

    def test_run_sh_starts_postgres_with_observability_settings(self):
        for setting in ('-c log_lock_waits=on', '-c deadlock_timeout=200ms', '-c log_min_duration_statement=500',
                        '-c log_parameter_max_length=0', '-c shared_preload_libraries=pg_stat_statements',
                        '-c "log_line_prefix=%m [%p] %u "'):
            self.assertIn(setting, RUN_TEXT)
        self.assertIn('echo "CREATE EXTENSION pg_stat_statements" | psql_admin postgres', RUN_TEXT)
        self.assertIn('cp -R "$PG_OBS" "$NODE_BOOT_FAILURE_LOG_DIR/postgres-world', RUN_TEXT)


class CloudRunSummaryTests(unittest.TestCase):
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


if __name__ == '__main__':
    unittest.main()
