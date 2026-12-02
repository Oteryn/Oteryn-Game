import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import portal


class PortalTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.work = Path(self.scratch.name)
        self.launches = self.work / "launches"
        self.binary = self.work / "test-portal"
        self.binary.write_text("#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$LOG\"\n"
                               "if [ \"$1\" = seed ]; then printf '%s\\n' '{\"purpose\":\"fresh_admission\"}'; fi\n")
        self.binary.chmod(0o700)
        self.ids = [str(portal.uuid7()) for _ in range(5)]
        account, world, channel, client, operation = self.ids
        with patch.dict("os.environ", {"ACCOUNT_PASSWORD": "local-test-password"}):
            portal.prepare(self.work, self.binary, account, "test@example.invalid", world,
                           channel, "17281", client, operation, "Local Walker", "p", "r", "c", "s")
        self.plan = {step["name"]: step["args"] for step in
                     json.loads((self.work / "seed-plan.json").read_text())["steps"]}
        root = self.work / "portal"
        root.mkdir()
        roles = ("native-evidence", "bootstrap-intents", "runtime-status", "scope-assignment", "lcfa")
        clients = {}
        for role in roles:
            cert, key = root / f"{role}.pem", root / f"{role}.key"
            cert.touch()
            key.touch()
            clients[role] = dict(san=f"{role}.example.invalid", cert=str(cert), key=str(key))
        ca = root / "ca.pem"
        ca.touch()
        self.report = dict(status="ready", outputDirectory=str(root), internalServerName="localhost",
                           caFile=str(ca), clients=clients,
                           baseUrls=dict(public="http://127.0.0.1:18080", internal="https://127.0.0.1:18543",
                                         gateway="http://127.0.0.1:18090"),
                           seed=self.plan.copy(), pending=[dict(step="nativeEvidence", error="not_applicable")])
        self.report["seed"]["route"] = dict(self.plan["route"], routeRevision="rt.1." + "1" * 32)

    def test_plan_binds_the_new_character_to_the_seeded_account_and_route(self):
        account, world, channel, client, operation = self.ids
        self.assertEqual(len(set(self.ids)), 5)
        self.assertTrue(all(value[14] == "7" and value[19] in "89ab" for value in self.ids))
        self.assertEqual(self.plan["route"], dict(worldId=world, channelId=channel, host="127.0.0.1",
                                                  port=17281, tlsServerName="localhost", version=1))
        self.assertEqual(self.plan["nativeClient"], dict(clientId=client))
        self.assertEqual(self.plan["intent"], dict(accountId=account, operationId=operation,
                         targetWorldId=world, requestedName="Local Walker", requestedSex="Female",
                         requestedVocation="Knight", profileRevision="p", rulesetRevision="r",
                         contentRevision="c", starterTemplateRevision="s"))

    def test_plan_reports_the_custody_seed_that_ran_before_serve(self):
        launcher = self.work / "portal-exec"
        with patch.dict("os.environ", {"LOG": str(self.launches)}):
            subprocess.run([launcher, "serve"], check=True)
            custody = json.dumps(self.plan["custody"], separators=(",", ":"))
            result = subprocess.check_output([launcher, "seed", "signing-custody", custody])
            failure = subprocess.run([launcher, "seed", "signing-custody", "{}"], capture_output=True)
        self.assertNotEqual(failure.returncode, 0)
        self.assertEqual(json.loads(result), {"purpose": "fresh_admission"})
        self.assertEqual(self.launches.read_text().splitlines(), [f"seed signing-custody {custody}", "serve"])

    def test_account_login_is_enabled_only_for_serve(self):
        self.binary.write_text(
            '#!/bin/sh\nprintf "%s\\n" "${OTERYN_ACCOUNT_LOGIN-unset}"\n'
        )
        launcher = self.work / "portal-exec"
        for role, expected in (("serve", "true"), ("worker", "unset"), ("gateway", "unset")):
            with self.subTest(role=role):
                actual = subprocess.check_output(
                    [launcher, role], env={"PATH": os.environ["PATH"]}, text=True
                )
                self.assertEqual(actual.strip(), expected)

    def test_report_requires_distinct_identity_files_and_sans(self):
        self.assertIn("runtime-status", portal.validate_report(self.report, self.work))
        runtime = self.report["clients"]["runtime-status"]
        native = self.report["clients"]["native-evidence"]
        for key in ("cert", "key", "san"):
            original = runtime[key]
            with self.subTest(key=key), self.assertRaises(ValueError):
                runtime[key] = native[key]
                portal.validate_report(self.report, self.work)
            runtime[key] = original

    def test_report_rejects_wrong_seed_scope_and_untrusted_endpoint(self):
        self.report["seed"]["route"]["channelId"] = self.ids[0]
        with self.assertRaisesRegex(ValueError, "seed binding"):
            portal.validate_report(self.report, self.work)
        self.report["baseUrls"]["internal"] = "https://username:secret@127.0.0.1:18543"
        with self.assertRaisesRegex(ValueError, "listener"):
            portal.validate_report(self.report, self.work)

    def test_down_is_idempotent_without_a_running_stack(self):
        state = self.work / "state"
        runner = Path(__file__).with_name("run.sh")
        for _ in range(2):
            subprocess.run(["bash", runner, "down"], check=True,
                           env={**os.environ, "LOGIN_LOCAL_STATE_DIR": str(state)}, timeout=10)
            self.assertEqual(list(state.iterdir()), [])

    def test_diagnostics_exports_only_known_fields(self):
        self.report["seed"]["account"]["password"] = "private-test-password"
        self.report["clients"]["lcfa"]["key"] = "private-key-path"
        (self.work / "portal/report.json").write_text(json.dumps(self.report))
        (self.work / "node.log").write_text(
            'timestamp event=character_bootstrap_failure trace=01934f10-7c00-7000-8000-000000000001 '
            'detail="stage=intent_read reason=source password=private-test-password"\n'
            'postgresql://login:private-test-password@localhost/postgres\n'
        )
        output = self.work / "diagnostics"
        subprocess.run(["python3", Path(__file__).with_name("diagnostics.py"), self.work, output], check=True)
        self.assertIn("stage=intent_read reason=source", (output / "node.log").read_text())
        for artifact in output.iterdir():
            self.assertNotIn("private-", artifact.read_text())
            self.assertNotIn("postgresql://", artifact.read_text())
