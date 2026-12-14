"""Operator guidance for new and historical account-ban operations."""

from pathlib import Path
import re
import unittest


README = (
    Path(__file__).resolve().parents[3]
    / "docs/contracts/admin-control/v1/README.md"
)


class Gpo0AccountBanRoutingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.readme = README.read_text(encoding="utf-8")

    def test_phase2_forms_route_new_account_bans_to_platform(self):
        forms = self.readme.split("### Phase-2 form choices\n", 1)[1]
        forms = " ".join(forms.split("\n## ", 1)[0].split())
        self.assertNotIn(
            "account ban profiles through ADM",
            forms,
            "Phase-2 form guide routes new account-ban applies and lifts through ADM",
        )
        self.assertIn(
            "Route new account-ban applies and lifts to Platform enforcement.",
            forms,
        )
        self.assertIn(
            "Use ADM for Character ban applies and lifts in the Game Enforcement store.",
            forms,
        )

    def test_executor_enablement_excludes_account_ban_issuance(self):
        executors = self.readme.split("### Sanction executors\n", 1)[1]
        executors = executors.split("\n## ", 1)[0]
        enabled = executors.split("Enable each operation", 1)[0]
        self.assertNotIn(
            "`sanction.ban.account`",
            enabled,
            "Sanction executor instructions tell operators to enable account-ban apply",
        )
        self.assertIn(
            "Restrict `sanction.revoke` issuance to the `ban_character` profile.",
            " ".join(executors.split()),
        )

    def test_operation_inventory_marks_legacy_account_ban_entries(self):
        account_ban = re.search(r"^\| `sanction\.ban\.account` .*", self.readme, re.M)
        self.assertIsNotNone(account_ban, "Missing historical apply schema entry")
        self.assertIn(
            "legacy receipt recovery",
            account_ban[0],
            "Operation inventory presents account-ban apply as an issuable ADM command",
        )
        revoke = re.search(r"^\| `sanction\.revoke` .*", self.readme, re.M)
        self.assertIsNotNone(revoke, "Missing revoke schema entry")
        self.assertIn("`ban_account` legacy receipt recovery", revoke[0])
