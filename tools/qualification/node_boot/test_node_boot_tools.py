#!/usr/bin/env python3
"""Tests for the node boot knobs, stack reuse, PostgreSQL observability, failure summary and timeline."""
from pathlib import Path
import importlib.util
import json
import os
import re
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
# NODE_BOOT_RUN_SH runs the run.sh tests against another copy (a saved baseline).
RUN_SH = Path(os.environ.get('NODE_BOOT_RUN_SH', HERE / 'run.sh'))
RUN_TEXT = RUN_SH.read_text()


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
        HERE.parents[2] / 'apps/game-server/src/qualification/client_phases',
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
        bootstrap = section('BOOTSTRAP_ACCOUNTS=(', 'readonly BOOTSTRAP_ACCOUNTS')
        for row in ('C16C', 'W10'):
            self.assertIn(f'"${row}_ACCOUNT_ID"', bootstrap)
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
              rev-parse) printf "%s\\n" {str(HERE.parents[2])!r} ;;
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
                    result = bash(f'exec /bin/bash "{RUN_SH}"', env | opt_in, HERE.parents[2])
                    self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                    self.assertEqual(result.stdout.strip(), expected)

    def test_unprivileged_runner_refuses_foreign_work_ancestor_before_spell_build(self):
        lifecycle = HERE.parent / 'game_platform' / 'lifecycle.sh'
        pin = re.search(r'^readonly GAME_PLATFORM_SHA=([a-f0-9]{40})$', lifecycle.read_text(), re.M)
        self.assertIsNotNone(pin)
        with tempfile.TemporaryDirectory() as temporary:
            bin_dir = self.preflight_bin(temporary)
            parent = Path(temporary, 'foreign')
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
            result = bash(f'exec /bin/bash "{RUN_SH}"', env, HERE.parents[2])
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

    def test_port_allocator_preserves_overrides_and_skips_occupied_ports(self):
        prepare = HERE.parent / "game_platform" / "prepare.py"
        with socket.socket() as occupied, socket.socket() as explicit:
            occupied.bind(("127.0.0.1", 0))
            occupied.listen()
            explicit.bind(("127.0.0.1", 0))
            override = str(explicit.getsockname()[1])
            command = [sys.executable, str(prepare), "--select-ports"]
            result = subprocess.run(command, env={"GAME_PLATFORM_NATIVE_PORT": override},
                                    check=True, capture_output=True, text=True)
            ports = dict(line.split("=") for line in result.stdout.splitlines())
            self.assertEqual(ports["GAME_PLATFORM_NATIVE_PORT"], override)
            self.assertEqual(len(ports), len(set(ports.values())))
            self.assertNotIn(str(occupied.getsockname()[1]), ports.values())
            for name, port in ports.items():
                if name != "GAME_PLATFORM_NATIVE_PORT":
                    with socket.socket() as probe:
                        probe.bind(("127.0.0.1", int(port)))
            conflict = subprocess.run(command, env={"NODE_BOOT_GAME_PORT": override,
                                                      "NODE_BOOT_PVP_GAME_PORT": override},
                                      capture_output=True, text=True)
            self.assertNotEqual(conflict.returncode, 0)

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
            result = bash(script, {'GAME_SOURCE': str(HERE.parents[2])}, cwd=work)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn('world_epoch=0 source=control_initializer bundle=none', result.stdout)
            sql = Path(work, 'epoch.sql').read_text()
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

    def test_fresh_world_has_disjoint_core_packet_mp_and_sweep_fixtures(self):
        fixtures = section('readonly ACCOUNT_ID=', 'readonly FRESH_KEY_ID=')
        fixtures += section("readonly INTENT_OPERATIONS=", "readonly INTERPRETATION=")
        fixtures += section('BOOTSTRAP_ACCOUNTS=(', 'source "$GAME_SOURCE/tools/qualification/node_boot/activation_wait.sh"')
        result = bash('set -Eeuo pipefail\nNODE_BOOT_WORLD=1\n' + fixtures
                      + '[[ ${#BOOTSTRAP_ACCOUNTS[@]} == "${#INTENT_OPERATIONS[@]}" ]]\n'
                      + '[[ ${#BOOTSTRAP_ACCOUNTS[@]} == "${#INTENT_NAMES[@]}" ]]\n'
                      + 'printf "%s\\n" "${BOOTSTRAP_ACCOUNTS[@]}"\n')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        accounts = result.stdout.splitlines()
        self.assertEqual(len(accounts), 37)
        self.assertEqual(len(set(accounts)), len(accounts))
        self.assertEqual(accounts[11], "01934f10-7c00-7000-8000-00000000000e")


class ReuseTests(unittest.TestCase):
    GUARD = re.search(r'(?ms)^if \[\[ "\$NODE_BOOT_REUSE_STACK" != 0 \]\]; then.*?^fi\n', RUN_TEXT)

    def run_guard(self, temp, mode, extra=''):
        guard = self.GUARD.group(0) if self.GUARD else 'echo GUARD_MISSING; exit 99\n'
        script = textwrap.dedent(f'''\
            set -Eeuo pipefail
            WORK={temp}/fresh; mkdir -p "$WORK"
            BASE={temp}/base
            GAME_SOURCE={HERE.parents[2]}
            NODE_BOOT_REUSE_STACK={mode}
            NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0
            NODE_BOOT_E2E_ONLY=rows
            PVP_GAME_PORT=17182; node_boot_pvp_default=17182
            PG_CONTAINER=fixture-postgres
            STACK_KEPT=0
            REUSE_STATE={temp}/state.env
            docker() {{ echo true; }}
            sudo() {{ return 0; }}
            {extra}
            ''') + guard + 'printf "kept=%s work=%s pid=%s fresh=%s\\n" "$STACK_KEPT" "$WORK" "$NODE_PID" "$([[ -e ' + f'{temp}/fresh' + ' ]] && echo yes || echo no)"\n'
        return bash(script)

    def save_state(self, temp):
        script = textwrap.dedent(f'''\
            set -Eeuo pipefail
            REUSE_STATE={temp}/state.env
            NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0; STACK_KEPT=0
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
            ''') + function('save_reuse_state') + '\nsave_reuse_state\necho "kept=$STACK_KEPT"\n'
        return bash(script)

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
        world = (HERE.parents[2] / "apps/game-server/src/qualification/client_phases/world.rs").read_text()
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
    def test_row_capture_directory_rejects_previous_run_evidence(self):
        script = """
set -Eeuo pipefail
fail() { echo "$*"; return 1; }
mkdir captures
""" + function('row_capture_directory') + """
row_capture_directory captures
touch captures/.previous-run
row_capture_directory captures
"""
        with tempfile.TemporaryDirectory() as root:
            result = bash(script, cwd=root)
        self.assertEqual(result.stdout, "captures\n")
        self.assertEqual(result.returncode, 1)
        self.assertIn("already used", result.stderr)

    def test_committed_assignment_replacement_reports_once_on_unavailable(self):
        script = """
set -Eeuo pipefail
WORLD_ID=w
CHANNEL_ID=c
report_args=(--report-config config)
ops() {
  printf 'called %s\n' "$*"
  case "$2" in
    replace)
      if [[ "$committed" == 1 ]]; then echo 'assignment=committed ownership_generation=2'; fi
      echo "report=ReportScopeAssignmentV1 world_id=w channel_id=c result=$outcome attempts=8" >&2
      return "$replace_status"
      ;;
    report) return "$report_status" ;;
  esac
}
""" + function('replace_and_report_assignment') + """
replace_and_report_assignment --request replace-c.json "${report_args[@]}"
"""
        for status, committed, outcome, report_status, expected_status, reports in [
            ('7', '1', 'unavailable', '0', 0, 1),
            ('7', '1', 'unavailable', '7', 7, 1),
            ('7', '0', 'unavailable', '0', 7, 0),
            ('7', '1', 'refused', '0', 7, 0),
            ('6', '1', 'unavailable', '0', 6, 0),
            ('0', '1', 'accepted', '0', 0, 0),
        ]:
            with self.subTest(status=status, committed=committed, outcome=outcome):
                result = bash(script, env={
                    'replace_status': status, 'committed': committed, 'outcome': outcome,
                    'report_status': report_status,
                })
                self.assertEqual(result.returncode, expected_status, result.stderr)
                self.assertEqual(result.stdout.count('called assignment replace '), 1)
                self.assertEqual(
                    result.stdout.count('called assignment report --world w --channel c --report-config config'),
                    reports,
                )

    def test_seam_requires_relay_readiness(self):
        script = """
set -Eeuo pipefail
WORLD_ID=test-world
node_log=node.log
await_relay_ready() {
  printf 'relay %s %s %s\n' "$@"
  return "$relay_status"
}
seam_stages() { echo seam; }
""" + function('seam_with_relay') + "\nseam_with_relay\n"
        relay = 'relay oteryn_node_boot test-world node.log\n'
        for world, status, exit_code, output in [
            ('1', '0', 0, relay + 'seam\n'),
            ('1', '1', 1, relay),
            ('0', '1', 0, 'seam\n'),
        ]:
            with self.subTest(world=world, status=status):
                result = bash(script, env={'NODE_BOOT_WORLD': world, 'relay_status': status})
                self.assertEqual(result.returncode, exit_code, result.stderr)
                self.assertEqual(result.stdout, output)

