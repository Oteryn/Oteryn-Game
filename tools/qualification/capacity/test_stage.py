import os
from pathlib import Path
import tempfile
import unittest
import uuid

import stage


class StageTest(unittest.TestCase):
    def test_only_exact_loopback_origins(self):
        self.assertEqual(stage.origin("https://localhost:5000", "https"), "https://localhost:5000")
        for value in ("https://localhost.example:4", "https://localhost:4/../",
                      "https://attacker@localhost:4", "https://127.0.0.1:4?x=3"):
            with self.subTest(value=value), self.assertRaises(stage.Refused):
                stage.origin(value, "https")

    def test_no_cross_origin_credentials(self):
        with self.assertRaises(stage.Refused):
            stage.local_url("https://localhost:4000", "https://127.0.0.1:5000/oauth/authorize")

    def test_only_form_with_expected_action(self):
        body = b'<form action="/en/login" method="post"><input type="hidden" name="_csrf" value="c"></form>'
        self.assertEqual(stage.form(body, "https://localhost:4/en/login", "https://localhost:4", "/en/login"),
                         ("https://localhost:4/en/login", {"_csrf": "c"}))
        bad = body.replace(b'action="/', b'action="https://invalid.example/')
        with self.assertRaises(stage.Refused):
            stage.form(bad, "https://localhost:4/en/login", "https://localhost:4", "/en/login")

    def test_callback_matches_state_and_port_and_is_not_followed(self):
        redirect = "http://127.0.0.1:4101/callback"
        self.assertEqual(stage.oauth_callback(redirect, "state", redirect + "?state=state&code=c"), "c")
        for suffix in ("?state=bad&code=c", "?state=state&code=a&code=b", "?state=state&code=a#spoof"):
            with self.assertRaises(stage.Refused):
                stage.oauth_callback(redirect, "state", redirect + suffix)
        with self.assertRaises(stage.Refused):
            stage.oauth_callback(redirect, "state", redirect.replace("4101", "4102") + "?state=state&code=a")

    def test_attempt_ref_is_v7(self):
        value = stage.attempt_ref()
        self.assertEqual(uuid.UUID(value).version, 7)
        self.assertNotEqual(value, stage.attempt_ref())

    def test_grant_must_match_scope_and_loopback_route(self):
        data = {"protocol_version": 2, "attempt_ref": "x", "world_id": "w", "channel_id": "c",
                "endpoint": {"host": "127.0.0.1", "port": 8, "tls_server_name": "localhost",
                             "alpn": stage.GAME_ALPN, "protocol_major": 1, "transport_profile": 1},
                "grant": {"profile": "oteryn-pre-admission-v1", "token": "one.two.three",
                          "valid_for_seconds": 30}}
        self.assertEqual(stage.checked_grant(data, "x", "w", "c", 8), "one.two.three")
        with self.assertRaises(stage.Refused):
            stage.checked_grant(data, "x", "w", "different", 8)
        data["endpoint"]["host"] = "8.8.8.8"
        with self.assertRaises(stage.Refused):
            stage.checked_grant(data, "x", "w", "c", 8)

    def test_roster_url_v1_requires_payload_version_two(self):
        character = {"character_id": "expected-character", "world_id": "expected-world",
                     "availability": "AVAILABLE"}
        body = {"protocol_version": 2, "characters": [character]}
        self.assertTrue(stage.roster_ready(body, "expected-character", "expected-world"))
        self.assertFalse(stage.roster_ready(dict(body, characters=[]), "expected-character", "expected-world"))
        with self.assertRaises(stage.Refused):
            stage.roster_ready(dict(body, protocol_version=1), "expected-character", "expected-world")
        with self.assertRaises(stage.Refused):
            stage.roster_ready(body, "unexpected-character", "expected-world")

    def test_driver_report_counts_failures_without_raw_fields(self):
        data = {"target": 3, "players": [{"failure": "step_reply_timeout"},
                                         {"failure": "private text", "failure_wire_code": 1103,
                                          "server_accepted_before_failure": True},
                                         {"failure": None}]}
        result = stage.safe_receipt(data, 3)
        self.assertEqual(result["player_failure_counts"], {"step_reply_timeout": 1, "other": 1})
        self.assertEqual(result["native_wire_refusal_counts"], {"1103": 1})
        self.assertEqual(result["native_accepted_before_failure"], 1)
        self.assertNotIn("players", result)

    def test_preaccepted_protocol_detail_exports_only_closed_fields(self):
        data = {"target": 3, "players": [
            {"failure": "game_bootstrap_join_unavailable", "failure_wire_code": 1051,
             "failure_entry_message": 14, "server_accepted_before_failure": False, "trace": "secret"},
            {"failure": "game_unexpected_entry_frame", "failure_entry_message": 4,
             "failure_expected_entry_message": 2, "server_accepted_before_failure": False},
            {"failure": "game_snapshot_invalid", "failure_entry_message": 1000001,
             "failure_expected_entry_message": "11", "server_accepted_before_failure": True},
        ]}
        receipt = stage.safe_receipt(data, 3)
        self.assertEqual(receipt["native_wire_refusal_counts"], {"1051": 1})
        self.assertEqual(receipt["native_entry_frame_counts"], {"14": 1, "4": 1})
        self.assertEqual(receipt["native_expected_entry_frame_counts"], {"2": 1})
        self.assertEqual(receipt["native_entry_frame_phase_counts"], {"before_server_accepted": 2})
        self.assertNotIn("players", receipt)
        self.assertNotIn("trace", receipt)

    def test_exit_zero_is_not_a_complete_capacity_receipt(self):
        with self.assertRaises(stage.Refused):
            stage.verify_completed_stage({"target": 10, "passed": True}, 10, 120)
        receipt = {"target": 1, "admitted": 1, "min_concurrent_admitted": 1, "measured_seconds": 120,
                   "unexpected_disconnects": 0, "admission_failures": 0, "failed_players": 0,
                   "accepted_steps_by_player": [2], "accepted_step_latency_ms": [7.0, 9.0],
                   "server_pacing_ms": [0, 4], "passed": True}
        stage.verify_completed_stage(receipt, 1, 120)
        with self.assertRaises(stage.Refused):
            stage.verify_completed_stage(dict(receipt, accepted_step_latency_ms=[7.0]), 1, 120)

    def test_private_grant_replaced_atomically_with_private_mode(self):
        with tempfile.TemporaryDirectory() as work:
            p = Path(work) / "grant"
            stage.private_write(p, "test token")
            self.assertEqual(p.read_text(), "test token")
            self.assertEqual(p.stat().st_mode & 0o777, 0o600)
            self.assertEqual(os.listdir(work), ["grant"])


if __name__ == "__main__":
    unittest.main()
