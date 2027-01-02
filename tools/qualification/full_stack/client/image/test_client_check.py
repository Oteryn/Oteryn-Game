"""Checks client_check.py with a stand-in client: python3 -m unittest test_client_check."""

import json
import os
import stat
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import client_check as check

ACCOUNT = {"email": "a@example.invalid", "password": "s3cret-value"}
SETTINGS = {
    "OTERYN_PLATFORM_URL": "https://p.invalid",
    "OTERYN_GATEWAY_URL": "https://g.invalid",
    "OTERYN_OAUTH_CLIENT_ID": "c",
    "OTERYN_DEV_ROOT": "/root.pem",
}
FAKE = """#!/usr/bin/env python3
import json, os, sys
steps = json.load(open(os.environ["OTERYN_CLIENT_SCENARIO"]))["steps"]
fail = os.environ.get("FAKE_FAIL")
with open(os.environ["OTERYN_CLIENT_EVENT_LOG"], "w") as log:
    for index, step in enumerate(steps, 1):
        if step["kind"] == fail:
            print(json.dumps({"event": "step_failed", "index": index, "step": fail,
                              "reason": "admission_failed", "class": "refused"}), file=log)
            sys.exit(1)
        print(json.dumps({"event": "step_ok", "index": index, "step": step["kind"]}), file=log)
sys.exit(int(os.environ.get("FAKE_EXIT", "0")))
"""


class ClientCheck(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        client = self.root / "oteryn-client"
        client.write_text(FAKE)
        client.chmod(client.stat().st_mode | stat.S_IXUSR)

    def run_check(self, scenario, **env):
        output = self.root / "out"
        output.mkdir()
        with mock.patch.object(check, "HOME", self.root), mock.patch.dict(
            os.environ, {**SETTINGS, **env}
        ):
            result = check.run(scenario, 1, ACCOUNT, output)
        for path in output.rglob("*"):
            self.assertNotIn(ACCOUNT["password"], path.read_text())
        return result

    def test_every_scenario_ends_with_logout(self):
        for name in ("login", "enter", "walk", "stay"):
            steps = check.scenario_steps(name, 5)
            self.assertEqual(steps[:4], check.ENTRY)
            self.assertEqual(steps[-1], check.LOGOUT)
        waits = [s for k, s in check.scenario_steps("stay", 5) if k == "wait"]
        self.assertEqual(sum(waits), 300)

    def test_a_complete_run_passes(self):
        passed, line = self.run_check("walk")
        self.assertTrue(passed)
        self.assertRegex(line, r"^PASS walk login=.*move_one_tilex4=.*logout=")

    def test_a_failed_step_is_named(self):
        passed, line = self.run_check("enter", FAKE_FAIL="await_admitted")
        self.assertFalse(passed)
        self.assertIn("step=await_admitted reason=admission_failed/refused", line)

    def test_a_bad_exit_after_all_steps_fails(self):
        passed, line = self.run_check("enter", FAKE_EXIT="3")
        self.assertFalse(passed)
        self.assertIn("step=exit reason=client_exit_3", line)

    def test_repeated_swapped_and_foreign_steps_fail(self):
        steps = check.scenario_steps("walk", 1)
        good = [
            {"event": "step_ok", "index": index, "step": step}
            for index, (step, _) in enumerate(steps, 1)
        ]
        swapped = [good[1], good[0], *good[2:]]
        foreign = [*good[:-1], {**good[-1], "step": "wait"}]
        longer = [*good, good[-1]]
        cases = [(good, True), ([good[0]] * len(good), False), (swapped, False)]
        for events, expected in [*cases, (foreign, False), (longer, False)]:
            progress = check.Progress(steps, 0)
            for event in events:
                progress.feed(event, 1)
            self.assertEqual(progress.summary("walk", 0)[0], expected, events)

    def test_account_file_is_strict(self):
        path = self.root / "account.json"
        for value in ([], {"email": "a"}, {**ACCOUNT, "extra": "x"}, {**ACCOUNT, "world": 1}):
            path.write_text(json.dumps(value))
            with self.assertRaises(ValueError):
                check.read_account(path)
        path.write_text(json.dumps({**ACCOUNT, "world": "w"}))
        self.assertEqual(check.read_account(path)["world"], "w")


if __name__ == "__main__":
    unittest.main()
