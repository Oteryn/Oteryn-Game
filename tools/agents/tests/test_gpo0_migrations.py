import hashlib
import unittest
from pathlib import Path


MIGRATIONS = Path(__file__).resolve().parents[3] / "apps/game-server/migrations"
FOUNDATION = MIGRATIONS / "3636_admin_effect_foundation.sql"
ACTIVATION = MIGRATIONS / "3691_enable_admin_effect_authority.sql"


class Gpo0MigrationTests(unittest.TestCase):
    def test_staging_foundation_keeps_its_applied_checksum(self):
        self.assertEqual(
            hashlib.sha256(FOUNDATION.read_bytes()).hexdigest(),
            "4b2ed5c490f1085698e0b51c31ce95158755451dd2bc5bd0359dd79816cfa3ee",
        )

    def test_activation_has_its_own_forward_version(self):
        self.assertTrue(ACTIVATION.is_file())
        activation_version = int(ACTIVATION.name.split("_", 1)[0])
        delivery_version = int(
            next(MIGRATIONS.glob("*_admin_rollback_preview.sql")).name.split("_", 1)[0]
        )
        self.assertGreater(activation_version, delivery_version)
        self.assertEqual(
            list(MIGRATIONS.glob(f"{activation_version:04d}_*.sql")), [ACTIVATION]
        )
