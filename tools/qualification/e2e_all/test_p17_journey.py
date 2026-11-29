"""Guard the shared target handoff between the indexed P17 rows."""
from pathlib import Path
import unittest


class P17JourneyTests(unittest.TestCase):
    def test_full_restores_client_row_target_before_final_logout(self):
        phases = Path(__file__).resolve().parents[3] / "apps/game-server/src/qualification/client_phases"
        full = (phases / "full_row_p17.rs").read_text()
        handoff = full.split('row.pass("removed-cast-refusal", denied);', 1)[1]
        handoff = handoff.split("logout_with_custody(&mut target", 1)[0]
        self.assertIn("settings(&mut target, &[0, initial.modes])", handoff)
        self.assertIn("list(&mut target).await? != initial", handoff)
        self.assertIn("initial_revision + 5", handoff)
