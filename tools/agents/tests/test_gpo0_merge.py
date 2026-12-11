"""Guard the historical migration and GPO-0 contract against merge drift."""

import hashlib
import unittest
from collections import Counter
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]


class Gpo0MergeTests(unittest.TestCase):
    def test_adm4_foundation_keeps_its_staging_checksum(self) -> None:
        migration = ROOT / "apps/game-server/migrations/3636_admin_effect_foundation.sql"
        self.assertEqual(
            hashlib.sha256(migration.read_bytes()).hexdigest(),
            "4b2ed5c490f1085698e0b51c31ce95158755451dd2bc5bd0359dd79816cfa3ee",
            "Keep migration 3636 byte for byte and introduce changes in a forward migration.",
        )

    def test_gpo0_contract_has_one_copy_of_each_section(self) -> None:
        contract = ROOT / "docs/contracts/admin-control/v1/gpo-0.md"
        headings = Counter(
            line for line in contract.read_text(encoding="utf-8").splitlines()
            if line.startswith(("# ", "## "))
        )
        self.assertEqual(headings["# Game Admin mutation prerequisites"], 1)
        self.assertEqual(headings["## Operation versions and result schema revisions"], 1)
        self.assertEqual([heading for heading, count in headings.items() if count > 1], [])
