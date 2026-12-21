"""Qualification refusal evidence from the real runtime monitor."""
import subprocess
import sys
import unittest

from pathlib import Path
from node_boot_test_support import bash, function, read_runner


class LogoutDiagnosticsTests(unittest.TestCase):
    def test_logout_retry_reports_prerequisite_and_elapsed_ms(self):
        monitor = read_runner(Path(__file__).with_name("run.sh")).split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        lines = [
            "oteryn-game-server event=logout_busy stage=condition_save held_ms=75 session=secret",
            "oteryn-game-server event=logout_busy stage=release_retry_lifted attempts=3 elapsed_ms=900",
            "oteryn-game-server event=logout_busy stage=secret elapsed_ms=secret",
        ]
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True, text=True, check=True,
        )
        self.assertIn(
            "event=logout_busy failure_stage=condition_save held_ms=75 observed_ms=",
            result.stdout,
        )
        self.assertIn(
            "event=logout_busy failure_stage=release_retry_lifted attempts=3 elapsed_ms=900 observed_ms=",
            result.stdout,
        )
        self.assertNotIn("secret", result.stdout)


class ProvisioningDiagnosticsTests(unittest.TestCase):
    def test_provisioning_refusals_report_safe_reasons_after_the_general_limit(self):
        monitor = read_runner(Path(__file__).with_name('run.sh')).split("<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1)[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        lines = [
            'oteryn-game-server event=qualification_fixture_refused '
            'reason=qualification_Item_commit:_Unavailable_RootUnavailable_ profile=paladin session=secret',
            'oteryn-game-server event=qualification_fixture_refused '
            'reason=qualification_build:_qualification_level_absent_from_the_served_progression_policy '
            'profile=knight-underlevel session=secret',
            'oteryn-game-server event=qualification_fixture_refused reason=malformed_request',
            'oteryn-game-server event=qualification_fixture_refused reason=secret profile=secret',
        ]
        script = prefix + '\nemitted = 128\n' + '\n'.join(f'report({line!r})' for line in lines)
        result = subprocess.run([sys.executable, '-c', script, 'unused', 'test', '1', '0'],
                                capture_output=True, text=True, check=True)
        self.assertIn('provision_step=Item_commit reason=RootUnavailable profile=paladin', result.stdout)
        self.assertIn('provision_step=build reason=qualification_level_absent_from_the_served_progression_policy '
                      'profile=knight-underlevel', result.stdout)
        self.assertIn('reason=malformed_request', result.stdout)
        self.assertIn('reason=unclassified', result.stdout)
        self.assertNotIn('secret', result.stdout)


class SoulpitAssignmentTests(unittest.TestCase):
    def test_soulpit_requires_a_world_with_the_template_region(self):
        script = function("soulpit_instance_enabled") + """
NODE_BOOT_WORLD=0 WORLD_REGIONS=126,121
if soulpit_instance_enabled; then exit 1; fi
NODE_BOOT_WORLD=1 WORLD_REGIONS=126,1210
if soulpit_instance_enabled; then exit 1; fi
WORLD_REGIONS='126,125;126,121;125,122'
soulpit_instance_enabled
"""
        result = bash("set -eu\n" + script)
        self.assertEqual(result.returncode, 0, result.stderr)
