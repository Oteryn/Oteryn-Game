"""Exercise the funded and unfunded Store qualification configurations."""

import json
import os
import runpy
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import tomllib

PLATFORM = Path(__file__).resolve().parent


class StoreBrowseTests(unittest.TestCase):
    def test_store_qualification_provisions_a_dedicated_client_and_funds_disposable_accounts(self):
        prepare = runpy.run_path(str(PLATFORM / "prepare.py"))
        composition = runpy.run_path(str(PLATFORM / "composition.py"))
        report = {
            "clients": {"runtime-status": {"san": "runtime-status.game.e2e.oteryn.test"}},
            "baseUrls": {"internal": "https://127.0.0.1:18543"},
            "seed": {"route": {"worldId": "world", "channelId": "channel", "routeRevision": "route"}},
        }
        for enabled in ("0", "1"):
            with self.subTest(enabled=enabled), TemporaryDirectory() as directory:
                work = Path(directory)
                binary = work / "oteryn-portal"
                binary.touch(mode=0o700)
                (work / "portal-meta.json").write_text(json.dumps({"executable": str(binary)}))
                argv = [
                    "prepare.py", directory, "a", "b", "world", "channel",
                    "fresh", "recovery", "fresh-key", "recovery-key", "a" * 40,
                ]
                with patch.dict(os.environ, {
                    "FULL_STACK_STORE": enabled,
                    "FULL_STACK_E2E": "0",
                    "NODE_BOOT_GAME_PORT": "17181",
                }, clear=True), patch.object(sys, "argv", argv):
                    prepare["main"]()
                rendered, _ = composition["node_documents"](report, "[platform]\n", work)
                node = work / "node.toml"
                node.write_text(rendered)
                if enabled == "0":
                    prepare["strip_store"](node)

                platform = tomllib.loads(node.read_text())["platform"]
                launcher = (work / "portal-exec").read_text()
                steps = json.loads((work / "seed-plan.json").read_text())["steps"]
                credits = [step["args"] for step in steps if step["entity"] == "coin-credit"]
                catalogues = [step["args"]["file"] for step in steps if step["entity"] == "store-catalog"]
                runtime = platform["runtime_status"]
                self.assertEqual(runtime["client_certificate_file"], str(work / "node/secrets/runtime-status.crt"))
                if enabled == "1":
                    self.assertIn("export PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED=true", launcher)
                    self.assertIn("""export PRODUCTS_ENTITLEMENTS_STORE_ENABLED_UNIT_KINDS='["ITEM","COSMETIC","SERVICE"]'""", launcher)
                    self.assertEqual(platform["store"], {
                        "client_certificate_file": str(work / "node/secrets/store.crt"),
                        "client_key_file": str(work / "node/secrets/store.key"),
                    })
                    self.assertEqual(catalogues, [str(PLATFORM.parents[2] / "rulesets/economy/store/platform-catalogue.json")])
                    self.assertEqual([(credit["accountId"], credit["amount"]) for credit in credits], [
                        ("a", 1000), ("b", 1000),
                    ])
                else:
                    self.assertIn("export PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED=false", launcher)
                    self.assertNotIn("store", platform)
                    self.assertEqual(credits, [])
                    self.assertEqual(catalogues, [])


if __name__ == "__main__":
    unittest.main()
