import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import client_replay


class P04ClientReplayTests(unittest.TestCase):
    def test_p04_registry_selects_the_replay_for_every_batch_covering_row_159(self):
        test = "e2e_p04_replays_query_and_refused_start_weekly"
        entries = client_replay.replay_targets()["P04.client"]
        self.assertEqual(len(entries), 1)
        registered_test, [(package, names)] = entries[0]
        self.assertEqual((registered_test, package), (test, "oteryn-client-ui"))
        self.assertIn("p04-binding.txt", names)
        self.assertIn("p04-master-availability.json", names)
        self.assertNotIn("p04_shop_oracle.txt", names)
        for batch, selected in (("159:1", True), ("158:2", True), ("159:0", False), ("160:1", False)):
            with self.subTest(batch=batch):
                self.assertEqual("P04.client" in client_replay.selected_rows(batch)[0], selected)

    def test_p04_rejects_missing_duplicate_and_substituted_capture_before_replay(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            log = root / "seam.log"
            binding = root / "p04-binding.txt"
            binding.write_bytes(b"original")
            digest = hashlib.sha256(binding.read_bytes()).hexdigest()
            claim = f"SEAM_EVIDENCE P04_CAPTURE_FILE name={binding.name} sha256={digest}\n"
            verdict = "SEAM_EVIDENCE e2e_capture scenario=P04.client status=CAPTURED\n"
            log.write_text(verdict + claim)
            self.assertTrue(client_replay.p04_binding_matches(root, {binding.name}, log))

            for case, claims, contents in (
                ("missing", "", b"original"),
                ("duplicate", claim * 2, b"original"),
                ("substituted", claim, b"substituted"),
            ):
                with self.subTest(case=case):
                    binding.write_bytes(contents)
                    log.write_text(verdict + claims)
                    with patch.object(client_replay.subprocess, "run") as run:
                        self.assertEqual(
                            client_replay.replay_cause(
                                "P04",
                                "oteryn-client-ui",
                                "e2e_p04_replays_query_and_refused_start_weekly",
                                {binding.name},
                                root,
                                client_replay.read_verdicts(log)["P04.client"],
                                log,
                            ),
                            "capture-binding-mismatch",
                        )
                        run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
