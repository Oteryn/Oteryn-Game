"""Shell contract tests: fake Compose/PostgreSQL; never contact Docker."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
BASE = ROOT / "tools/qualification/full_stack/game_node.sh"
DIGEST = "a" * 64
MOCK = r'''
set -euo pipefail
source "$1"
GAME_SOURCE=$2
case_mode=$3
FULL_STACK_CAPACITY_ACCOUNTS=10
FULL_STACK_PREBUILT=1
COMPOSE_PROJECT_NAME=ofs-capacity-test
FULL_STACK_RUN_NONCE=00000000000000000000000000000000
WORLD_ID=world
CHANNEL_ID=channel
action=up
fail() { printf '%s\n' "$*" >&2; return 1; }
check_project() { return 0; }
compose() {
  case "$*" in
    *" -q game") printf 'aaaaaaaaaaaa\n' ;;
    *" -q game-pg") printf 'bbbbbbbbbbbb\n' ;;
    *) return 1 ;;
  esac
}
docker() {
  case "$*" in
    *fullstack-lock)
      [[ "$case_mode" != wrong_owner ]] || return 1
      printf '%s\n' "$COMPOSE_PROJECT_NAME|$FULL_STACK_RUN_NONCE"
      ;;
    *aaaaaaaaaaaa) printf '%s\n' "$COMPOSE_PROJECT_NAME|$FULL_STACK_RUN_NONCE|game|true" ;;
    *bbbbbbbbbbbb) printf '%s\n' "$COMPOSE_PROJECT_NAME|$FULL_STACK_RUN_NONCE|game-pg|true" ;;
    *) return 1 ;;
  esac
}
game_condition() {
  [[ "$case_mode" != wrong_log && "$1" == *"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"* ]]
}
game_psql() {
  local data
  data="$(cat)"
  printf '%s\n' 'SQL reached' >&2
  if [[ "$data" == PREPARE* ]]; then
    [[ "$*" == *"world=world"* && "$*" == *"channel=channel"* &&
      "$(grep -c '^EXECUTE capacity_world_epoch(' <<<"$data")" == 2 &&
      "$data" == *game_world_reset_initialize* ]] || return 1
    case "$case_mode" in
      valid_replay) printf 'f\nf\n' ;;
      bad_initializer) printf 't\nt\n' ;;
      *) printf 't\nf\n' ;;
    esac
  else
    [[ "$data" == *"BEGIN READ ONLY;"* && "$data" == *"RETIRING"* &&
      "$data" == *"BERLIN_06"* && "$data" == *"calendar_revision = 1"* ]] || return 1
    if [[ "$case_mode" == bad_readback ]]; then printf 'f\n'; else printf 't\n'; fi
  fi
}
case "$case_mode" in
  off) unset FULL_STACK_CAPACITY_ACCOUNTS ;;
  invalid_count) FULL_STACK_CAPACITY_ACCOUNTS=257 ;;
  outside) COMPOSE_PROJECT_NAME=not-owned ;;
esac
capacity_initialize_world_epoch
'''


class CapacityWorldEpoch(unittest.TestCase):
    def execute(self, mode, production=False):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pin = root / "content/world/pins/oteryn.json"
            pin.parent.mkdir(parents=True)
            pin.write_text(json.dumps({"schema": "OTERYN_WORLD_PIN/v2", "production": production,
                                       "digest": DIGEST}), encoding="utf-8")
            sql = root / "tools/qualification/node_boot/world_epoch.sql"
            sql.parent.mkdir(parents=True)
            sql.write_text("SELECT game_world_reset_initialize();\n", encoding="utf-8")
            return subprocess.run(["bash", "-c", MOCK, "mock", str(BASE), str(root), mode],
                                  text=True, capture_output=True, timeout=5)

    def test_control_init_and_identical_replay(self):
        for mode in ("fresh", "valid_replay"):
            with self.subTest(mode=mode):
                output = self.execute(mode)
                self.assertEqual(output.returncode, 0, output.stderr)
                self.assertIn("epoch=0 replay=idempotent", output.stdout)
                self.assertEqual(output.stderr.count("SQL reached"), 2)

    def test_ownership_mode_pin_and_bundle_gate_before_sql(self):
        for mode, production in (("bad_pin", True), ("wrong_owner", False),
                                  ("wrong_log", False), ("outside", False), ("invalid_count", False)):
            with self.subTest(mode=mode):
                output = self.execute(mode, production)
                self.assertNotEqual(output.returncode, 0)
                self.assertNotIn("SQL reached", output.stderr)
        output = self.execute("off")
        self.assertEqual(output.returncode, 0)
        self.assertNotIn("SQL reached", output.stderr)

    def test_unexpected_initializer_and_readback_both_refuse(self):
        for mode in ("bad_initializer", "bad_readback"):
            with self.subTest(mode=mode):
                self.assertNotEqual(self.execute(mode).returncode, 0)
