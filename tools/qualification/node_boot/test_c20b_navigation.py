"""Keep C20b navigation on its single-attempt wire path."""
from pathlib import Path
import unittest


ROW = (
    Path(__file__).resolve().parents[3]
    / "apps/game-server/src/qualification/client_phases/client_row_c20b.rs"
)


class C20bNavigationTests(unittest.TestCase):
    def test_c20b_uses_first_attempt_steps(self):
        source = ROW.read_text()
        self.assertNotIn("travel_to_spawn(", source)
        self.assertNotIn("step_retrying(", source)
        self.assertEqual(source.count("harness_support::route_step("), 1)
        self.assertNotIn("client.step(", source)
        self.assertIn("let site = approach_encounter(", source)
        self.assertIn("let attacker = parse_spawned_entity(", source)


if __name__ == "__main__":
    unittest.main()
