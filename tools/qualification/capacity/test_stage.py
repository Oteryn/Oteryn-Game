import os
from pathlib import Path
import json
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

    def test_warmup_lane_manifest_is_digest_and_cardinality_bound(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "lanes.json"
            good = {"bundle_digest": "a" * 64, "interval_seconds": 240,
                    "lanes": [[[100, 100, 7], [101, 100, 7]]]}
            path.write_text(json.dumps(good))
            self.assertEqual(stage.warmup_manifest(path, 1), good)
            with self.assertRaisesRegex(stage.Refused, "warmup_manifest_scope"):
                stage.warmup_manifest(path, 2)
            for updates, reason in (
                ({"bundle_digest": "b" * 63}, "warmup_manifest_bundle"),
                ({"lanes": [[[100, 100, 7], [101, 101, 7]]]}, "warmup_manifest_lane"),
                ({"lanes": [[[100, 100, 7], [101, 100, 6]]]}, "warmup_manifest_lane"),
                ({"lanes": [[[100, 100, 7], [True, 100, 7]]]}, "warmup_manifest_lane"),
            ):
                path.write_text(json.dumps(dict(good, **updates)))
                with self.assertRaisesRegex(stage.Refused, reason):
                    stage.warmup_manifest(path, 1)

    def test_ramp_requires_ordered_exact_held_native_proofs(self):
        def mark(threshold, **updates):
            return dict({"threshold": threshold, "held_seconds": 30, "continuously_connected": threshold,
                         "route_bound_snapshots": threshold, "fresh_probe_acks": threshold}, **updates)
        self.assertEqual(stage.ramp_thresholds(250), (10, 20, 50, 100, 250))
        good = {"target": 20, "passed": True, "scenario": "native_login_ramp",
                "admitted": 20, "min_concurrent_admitted": 20, "measured_seconds": 0,
                "unexpected_disconnects": 0, "admission_failures": 0, "failed_players": 0,
                "native_ramp_marks": [mark(10), mark(20)]}
        sanitized = stage.safe_receipt(good, 20)
        stage.verify_completed_ramp(sanitized, 20, 30)
        for incomplete in ([mark(20)], [mark(10, fresh_probe_acks=9), mark(20)],
                           [mark(10), mark(20, route_bound_snapshots=19)]):
            with self.assertRaises(stage.Refused):
                candidate = stage.safe_receipt(dict(good, native_ramp_marks=incomplete), 20)
                stage.verify_completed_ramp(candidate, 20, 30)
        with self.assertRaises(stage.Refused):
            stage.verify_completed_ramp(sanitized, 20, 35)

    def test_small_parking_canary_requires_ordered_fresh_holds_and_no_empty_proof(self):
        def mark(threshold, **updates):
            return dict({"threshold": threshold, "held_seconds": 30, "continuously_connected": threshold,
                         "route_bound_snapshots": threshold, "fresh_probe_acks": threshold}, **updates)
        self.assertEqual(stage.ramp_thresholds(1, True), (1,))
        self.assertEqual(stage.ramp_thresholds(2, True), (1, 2))
        self.assertEqual(stage.ramp_thresholds(20), (10, 20))
        with self.assertRaises(stage.Refused):
            stage.ramp_thresholds(10, True)
        for target in (1, 2):
            good = {"target": target, "passed": True, "scenario": "native_login_ramp",
                    "admitted": target, "min_concurrent_admitted": target, "measured_seconds": 0,
                    "unexpected_disconnects": 0, "admission_failures": 0, "failed_players": 0,
                    "native_ramp_marks": [mark(n) for n in range(1, target + 1)]}
            stage.verify_completed_ramp(stage.safe_receipt(good, target, True), target, 30, True)
            for marks in ([], [mark(target, fresh_probe_acks=0)], [mark(n) for n in range(2, target+1)]):
                with self.assertRaises(stage.Refused):
                    stage.verify_completed_ramp(stage.safe_receipt(dict(good, native_ramp_marks=marks), target, True),
                                                target, 30, True)
            with self.assertRaises(stage.Refused):
                stage.verify_completed_ramp(dict(good, native_ramp_marks=[]), target, 30)

    def test_canary_parking_requires_two_reciprocal_moves_per_player_and_clean_logout(self):
        plan = {"parking_paths": [[[0, 0, 7]], [[0, 1, 7], [0, 2, 7]]]}
        receipt = {"newhaven_entry_steps_verified": 10, "parking_players_verified": 2, "parking_steps_verified": 7, "clean_logout_count": 2}
        stage.verify_completed_parking(receipt, 2, plan)
        for wrong in ({"newhaven_entry_steps_verified": 5}, {"parking_players_verified": 1}, {"parking_steps_verified": 6}, {"clean_logout_count": 1}):
            with self.assertRaises(stage.Refused):
                stage.verify_completed_parking(dict(receipt, **wrong), 2, plan)

    def test_parking_rejects_transit_through_both_earlier_lane_endpoints(self):
        plan = {"schema": "oteryn-capacity-newhaven-source-candidate/v1",
                "game_map_source": "ca4a171c35e4e3715a3048a95e7ea4a5ac605b92",
                "world_bundle_digest": stage.PINNED_NEWHAVEN, "floor": 7,
                "entry": {"start": [32534, 32513], "steps": "EEESE",
                          "authored_portal": [32538, 32514], "expected_landing": [32544, 32515]},
                "lanes": [{"a": [32545, 32514], "b": [32545, 32513], "approach": "EN", "step": "N"},
                          {"a": [32543, 32514], "b": [32543, 32513], "approach": "WN", "step": "N"}]}
        result = stage.parse_parking_plan(plan, 2)
        self.assertEqual(result["parking_paths"][1], [[32543, 32515, 7], [32543, 32514, 7]])
        self.assertEqual(stage.parking_budget_seconds(result, 250), 36)
        for blocked in ([32545, 32514], [32545, 32513]):
            result2 = dict(plan, lanes=[plan["lanes"][0],
                                       {"a": [32546, 32513], "b": [32546, 32512],
                                        "approach": "NENE" if blocked[-1] == 32514 else "NNEE",
                                        "step": "N"}])
            with self.assertRaisesRegex(stage.Refused, "park_plan_transit"):
                stage.parse_parking_plan(result2, 2)

    def test_parking_marker_cannot_confuse_transit_with_liveness(self):
        receipt = {"index": 2, "entry_steps": 5, "approach_steps": 49, "reciprocal_steps": 2,
                   "elapsed_ms": 24000, "remaining_enrollment_ms": 100000}
        self.assertEqual(stage.checked_parked_mark(receipt, 2, 49), receipt)
        for broken in ({"reciprocal_steps": 0}, {"approach_steps": 48}, {"index": 1},
                       {"remaining_enrollment_ms": 0}, {"elapsed_ms": True}):
            with self.assertRaisesRegex(stage.Refused, "parked_receipt_mismatch"):
                stage.checked_parked_mark(dict(receipt, **broken), 2, 49)

    def test_private_grant_replaced_atomically_with_private_mode(self):
        with tempfile.TemporaryDirectory() as work:
            p = Path(work) / "grant"
            stage.private_write(p, "test token")
            self.assertEqual(p.read_text(), "test token")
            self.assertEqual(p.stat().st_mode & 0o777, 0o600)
            self.assertEqual(os.listdir(work), ["grant"])


if __name__ == "__main__":
    unittest.main()
