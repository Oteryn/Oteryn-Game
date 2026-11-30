"""The G22 profile uses the pinned portal's dedicated Store identity."""

import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib
import unittest
from unittest.mock import patch


PLATFORM = Path(__file__).resolve().parents[1] / "game_platform"


class StoreBrowseTests(unittest.TestCase):
    def test_g22_fixture_evidence_matches_the_platform_seed_plan(self):
        prepare = runpy.run_path(str(PLATFORM / "prepare.py"))
        with TemporaryDirectory() as directory:
            work = Path(directory)
            binary = work / "oteryn-portal"
            binary.touch(mode=0o700)
            (work / "portal-meta.json").write_text(json.dumps({"executable": str(binary)}))
            args = ["prepare.py", directory, "a", "b", "world", "channel", "f", "r", "fk", "rk", "c", "d"]
            stdout = io.StringIO()
            with patch.object(sys, "argv", args), patch.dict(os.environ, {
                "NODE_BOOT_G22": "1", "NODE_BOOT_GAME_PORT": "17181",
            }), contextlib.redirect_stdout(stdout):
                prepare["main"]()

            fixtures = {step["name"]: step["args"] for step in
                        json.loads((work / "seed-plan.json").read_text())["steps"]}
            catalogue = Path(fixtures["g22Catalogue"]["file"]).read_bytes()
            prefix = "SEAM_EVIDENCE FIXTURE row=G22 source=platform-seed-plan name="
            self.assertEqual(stdout.getvalue().splitlines(), [
                f"{prefix}g22Catalogue file=rulesets/economy/store/platform-catalogue.json "
                f"sha256={hashlib.sha256(catalogue).hexdigest()} offers={len(json.loads(catalogue)['offers'])}",
                f"{prefix}g22Wallet coins={fixtures['g22Wallet']['amount']}",
                f"{prefix}g22DisconnectWallet coins={fixtures['g22DisconnectWallet']['amount']}",
            ])

    def test_g22_selection_uses_the_same_batch_parser(self):
        source = (PLATFORM.parent / "node_boot/run.sh").read_text()
        selection = source.split("node_boot_row_selection() {", 1)[1].split("\n}\n", 1)[0]
        for batch, groups, expected in [
            ("254:1", "rows", "G22.full"),
            ("+0253:2", "core, rows", "G22.full"),
            ("308:1", "rows", "G22.client"),
            ("g22", "rows", "G22.full\nG22.client"),
            ("g22", "core", ""),
            ("all", "", "G22.full\nG22.client"),
            ("253:1", "rows", ""),
            ("254:1", "core", ""),
        ]:
            with self.subTest(batch=batch, groups=groups):
                result = subprocess.run(
                    ["bash", "-c", "node_boot_row_selection() {" + selection +
                     "\n}\nnode_boot_row_selection g22"],
                    env={**os.environ, "OTERYN_E2E_ROW_BATCH": batch, "NODE_BOOT_E2E_ONLY": groups},
                    capture_output=True, text=True, check=True,
                )
                self.assertEqual(result.stdout.strip(), expected)

    def test_g22_store_browse_wires_purpose_identity_and_enables_balance(self):
        report = {
            "clients": {"runtime-status": {"san": "runtime-status.game.e2e.oteryn.test"}},
            "baseUrls": {"internal": "https://127.0.0.1:18543"},
            "seed": {"route": {"worldId": "world", "channelId": "channel", "routeRevision": "route"}},
        }
        composition = runpy.run_path(str(PLATFORM / "composition.py"))
        with TemporaryDirectory() as directory:
            work = Path(directory)
            binary = work / "oteryn-portal"
            binary.touch(mode=0o700)
            (work / "portal-meta.json").write_text(f'{{"executable":"{binary}"}}')
            prepare = runpy.run_path(str(PLATFORM / "prepare.py"))
            argv = ["prepare.py", directory, "a", "b", "world", "channel", "f", "r", "fk", "rk"]
            for enabled in ("0", "1"):
                with self.subTest(enabled=enabled), patch.dict(os.environ, {
                    "NODE_BOOT_STORE_BROWSE": enabled,
                    "NODE_BOOT_GAME_PORT": "17181",
                }), patch.object(sys, "argv", argv):
                    prepare["main"]()
                    launcher = (work / "portal-exec").read_text()
                    rendered, _ = composition["node_documents"](report, "[platform]\n", work)
                    platform = tomllib.loads(rendered)["platform"]
                    store = platform.get("store")
                    flag = "export PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED=true"
                    if enabled == "1":
                        self.assertIn(flag, launcher)
                        self.assertIn("export PRODUCTS_ENTITLEMENTS_STORE_ENABLED_UNIT_KINDS='[]'", launcher)
                        self.assertEqual(platform.get("world_event_outcomes"), {"enabled": False})
                        self.assertEqual(store, {
                            "client_certificate_file": str(work / "node/secrets/store.crt"),
                            "client_key_file": str(work / "node/secrets/store.key"),
                        })
                    else:
                        self.assertNotIn(flag, launcher)
                        self.assertIsNone(store)
                        self.assertIsNone(platform.get("world_event_outcomes"))
