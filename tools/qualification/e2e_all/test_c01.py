"""C01 capture runner and reference-content regressions."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
with patch.object(sys, "path", [str(ROOT / "tools/qualification/node_boot"), *sys.path]):
    from client_replay import selected_rows as replay_rows
    from row_selection import selected_rows


class C01Tests(unittest.TestCase):
    def test_global_coin_weights_in_both_item_sources(self):
        # TibiaWiki Gold Coin (15.12.c7d92c), Platinum Coin, Crystal Coin.
        expected = {"3031": 1, "3035": 10, "3043": 10}
        directory = ROOT / "content/items/definitions"
        for name in ("spell-native-profiles.json", "items-17500-17999.json"):
            with self.subTest(source=name):
                weights = {}
                for record in json.loads((directory / name).read_text())["records"]:
                    definition = record.get("definition", record)
                    key = (definition.get("identity", {}).get("key")
                           or definition["production_definition"]["production_key"])
                    coin = key.removeprefix("oteryn:item.tibia.i")
                    if coin in expected:
                        weights[coin] = definition["semantics"]["physical"]["value"]["weight"]["value"]
                self.assertEqual(weights, expected)

    def test_c01_client_is_selected_by_either_dispatch_index(self):
        for batch, expected in (("88:1", {"C01.client": False}),
                                ("6:1", {"C01.full": False, "C01.client": False})):
            with self.subTest(batch=batch), patch.dict(os.environ, {
                "NODE_BOOT_E2E_ONLY": "rows", "OTERYN_E2E_ROW_BATCH": batch,
            }):
                self.assertEqual(selected_rows(), expected)
                self.assertEqual(replay_rows(batch)[0], set(expected))

    def test_c01_named_replay_uses_only_this_runs_capture_and_admission(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            prior, current = root / "prior", root / "current"
            prior.mkdir()
            current.mkdir()
            character = "01" * 16
            old = f"{character} {'02' * 16}"
            new = f"{character} {'03' * 16}"
            for directory in (prior, current):
                (directory / "c01.capture").write_text(old + "\n")
            log = root / "node.log"
            log.write_text(f"SEAM_EVIDENCE C01_CAPTURE_ADMISSION {new}\n")
            script = """
                set -uo pipefail
                source tools/qualification/e2e_all/c01_replay.sh
                CARGO=record_replay
                old_admission=$4
                record_replay() {
                    if [[ "$(cat "$E2E_ALL_CAPTURE_DIR/c01.capture")" != "${OTERYN_C01_ADMISSION:-$old_admission}" ]]; then
                        return 1
                    fi
                    printf 'C01_SHIPPED_REPLAY_PASS\n'
                    printf 'test result: ok. 1 passed; 0 failed; 0 ignored;\n'
                }
                export E2E_ALL_CAPTURE_DIR="$1"
                export OTERYN_C01_ADMISSION="$old_admission"
                run_c01_replay "$3" "$2" "$5"
            """
            args = ["bash", "-c", script, "c01-replay", str(prior), str(current),
                    str(root / "replay.log"), old, str(log)]
            # A prior capture in even the correct root must fail the current admission bind.
            result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0, result.stdout)
            (current / "c01.capture").write_text(new + "\n")
            result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
