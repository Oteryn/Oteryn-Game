"""The G25 shard alone provisions Platform's purpose-separated Wallet API."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


NODE_BOOT = Path(__file__).resolve().parent
PREPARE = NODE_BOOT.parent / "game_platform" / "prepare.py"


class CoinSourceTests(unittest.TestCase):
    def test_g25_selects_the_coin_source(self):
        env = {**os.environ, "NODE_BOOT_E2E_ONLY": "rows", "OTERYN_E2E_ROW_BATCH": "257:1"}
        result = subprocess.run(
            [sys.executable, NODE_BOOT / "row_selection.py", "G25.full"],
            env=env, check=True, capture_output=True, text=True,
        )
        self.assertEqual(result.stdout.strip(), "1")
        env["OTERYN_E2E_ROW_BATCH"] = "256:1"
        result = subprocess.run(
            [sys.executable, NODE_BOOT / "row_selection.py", "G25.full"],
            env=env, check=True, capture_output=True, text=True,
        )
        self.assertEqual(result.stdout.strip(), "0")

    def test_g25_enables_and_funds_platform_wallet(self):
        for enabled in ("0", "1"):
            with self.subTest(enabled=enabled), tempfile.TemporaryDirectory() as temporary:
                work = Path(temporary)
                # Inspect the launcher without invoking the Platform binary.
                (work / "portal-meta.json").write_text('{"executable": "/bin/true"}')
                subprocess.run(
                    [sys.executable, PREPARE, work, "a", "b", "world", "channel",
                     "fresh", "recovery", "fresh-id", "recovery-id", "packet-a", "packet-b"],
                    env={**os.environ, "NODE_BOOT_GAME_PORT": "17181",
                         "NODE_BOOT_G25_COIN_SOURCE": enabled},
                    check=True, capture_output=True,
                )
                launcher = (work / "portal-exec").read_text()
                for flag in ("PORTAL_COIN_TRANSFERS_ENABLED", "PORTAL_COIN_MARKET_ENABLED"):
                    self.assertEqual(f"{flag}=true" in launcher, enabled == "1")
                steps = json.loads((work / "seed-plan.json").read_text())["steps"]
                credits = [step for step in steps if step["entity"] == "coin-credit"]
                self.assertEqual(len(credits), int(enabled))
                if credits:
                    credit = credits[0]
                    self.assertEqual(credit["args"]["accountId"], "packet-b")
                    self.assertEqual(credit["args"]["amount"], 25)
                    sender = next(step for step in steps if step["name"] == "accountD")
                    self.assertLess(steps.index(sender), steps.index(credit))
