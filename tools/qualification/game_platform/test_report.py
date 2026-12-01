import json
from pathlib import Path
import tempfile
import unittest

from report import CLIENTS, validate, validate_directory_seed


class PlatformReportTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        root = self.work / "portal"
        root.mkdir()
        artifact = str(root / "artifact")
        Path(artifact).touch()
        route = {"routeRevision": "rt.1." + "a" * 32}
        (self.work / "route-input.json").write_text(json.dumps(route))
        self.report = {
            "status": "ready",
            "database": "portal_e2e_fixture",
            "outputDirectory": str(root),
            "baseUrls": {
                "public": "http://127.0.0.1:18080",
                "internal": "https://127.0.0.1:18543",
                "gateway": "http://127.0.0.1:18090",
                "nativeAdmission": "http://127.0.0.1:18091",
            },
            "internalServerName": "localhost",
            "clients": {
                name: {"san": f"{name}.test", "cert": artifact, "key": artifact}
                for name in CLIENTS | {"journal-items", "journal-progress"}
            },
            "caFile": artifact,
            "logs": dict.fromkeys(("migrate", "serve", "worker", "gateway"), artifact),
            "seed": {
                **dict.fromkeys(
                    ("accountA", "accountB", "world", "nativeClient", "freshTrust", "recoveryTrust"),
                    {},
                ),
                "route": route,
                "routeReplay": route.copy(),
            },
            "pending": [],
        }

    def test_accepts_both_platform_identity_sets(self):
        validate(self.report, self.work)
        del self.report["clients"]["journal-items"]
        del self.report["clients"]["journal-progress"]
        validate(self.report, self.work)

    def test_rejects_incomplete_journal_identity_set(self):
        del self.report["clients"]["journal-items"]
        with self.assertRaisesRegex(ValueError, "missing_client_identity"):
            validate(self.report, self.work)

    def test_rejects_overlapping_journal_identity(self):
        clients = self.report["clients"]
        clients["journal-items"]["san"] = clients["native-evidence"]["san"]
        with self.assertRaisesRegex(ValueError, "overlapping_client_identities"):
            validate(self.report, self.work)

    def test_directory_seed_requires_the_exact_platform_receipt(self):
        expected = {"worldId": "world", "channelId": "channel", "name": "Entry",
                    "pvpType": "OPTIONAL_PVP", "region": "local"}
        (self.work / "seed-plan.json").write_text(json.dumps({"steps": [{
            "name": "channelDirectory", "entity": "channel-directory", "args": expected,
        }]}))
        receipts = self.report["seed"]
        with self.assertRaisesRegex(ValueError, "channel_directory_seed_mismatch"):
            validate_directory_seed(self.report, self.work)

        receipts["channelDirectory"] = {"entity": "channelDirectory", **expected}
        validate_directory_seed(self.report, self.work)
        for field, value in receipts["channelDirectory"].items():
            with self.subTest(field=field):
                receipts["channelDirectory"][field] = "wrong"
                with self.assertRaisesRegex(ValueError, "channel_directory_seed_mismatch"):
                    validate_directory_seed(self.report, self.work)
                receipts["channelDirectory"][field] = value
