"""Check that the browser adapter keeps credentials and callbacks on their own origins."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from native_browser import authorization, callback, csrf


class NativeBrowserTests(unittest.TestCase):
    origin = "http://127.0.0.1:18080"
    redirect = "http://127.0.0.1:18099/callback"

    def test_authorization_requires_platform_and_loopback(self):
        url = f"{self.origin}/oauth/authorize?redirect_uri={self.redirect}&state=nonce"
        self.assertEqual(authorization(self.origin, url)["state"], "nonce")
        for invalid in (
            url.replace(":18080", ":18081"),
            url.replace("18099/callback", "18099/wrong"),
            url.replace("redirect_uri=http://127.0.0.1", "redirect_uri=http://localhost"),
            url + "&state=second",
        ):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                authorization(self.origin, invalid)

    def test_callback_must_match_native_listener_and_state(self):
        fields = {"redirect_uri": self.redirect, "state": "nonce"}
        good = f"{self.redirect}?state=nonce&code=opaque"
        self.assertEqual(callback(fields, good), good)
        for invalid in (good.replace(":18099", ":18100"), good.replace("nonce", "wrong"), good + "&code=extra"):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                callback(fields, invalid)

    def test_native_lane_seeds_a_distinct_third_account(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / "portal-meta.json").write_text(json.dumps({"executable": sys.executable}))
            prepare = Path(__file__).with_name("prepare.py")
            accounts = [f"01934f10-7c00-7000-8000-{n:012d}" for n in (1, 2, 3)]
            subprocess.run(
                [sys.executable, str(prepare), directory, *accounts[:2],
                 "world", "channel", "fresh-key", "recovery-key", "fresh-id", "recovery-id", accounts[2]],
                env={**os.environ, "NODE_BOOT_LIFECYCLE": "game_platform", "NODE_BOOT_GAME_PORT": "17183"},
                check=True, capture_output=True,
            )
            plan = json.loads((work / "seed-plan.json").read_text())
            self.assertEqual(
                [(step["name"], step["args"]["accountId"]) for step in plan["steps"] if step["entity"] == "account"],
                list(zip(("accountA", "accountB", "accountC"), accounts)),
            )
            channel, route, replay, directory_seed = plan["steps"][-4:]
            self.assertEqual([step["name"] for step in (channel, route, replay)],
                             ["channel", "route", "routeReplay"])
            self.assertEqual(directory_seed, {
                "name": "channelDirectory", "entity": "channel-directory",
                "args": {**channel["args"], "name": "Entry", "pvpType": "OPTIONAL_PVP", "region": "local"},
            })
            identity = json.loads((work / "identity.json").read_text())
            self.assertEqual([account["accountId"] for account in identity["accounts"]], accounts)

    def test_csrf_requires_platform_form_token(self):
        token = "ab" * 32
        self.assertEqual(csrf(f'<input name="_csrf" value="{token}">'), token)
        with self.assertRaises(ValueError):
            csrf('<input name="_csrf" value="missing">')
