import contextlib
import io
import json
import os
from pathlib import Path
import tempfile
from threading import Event, Lock
import time
from types import SimpleNamespace
import unittest
from unittest import mock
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


BASE = 1_800_000_000_000.0


def arrivals(requested, within, late=0, spread=0.0):
    """A driver report: `within` players in time, `late` too late, the rest refused."""
    players = []
    for index in range(requested):
        row = {"index": index, "failure": None, "grant_ready_boot_ms": BASE + 200,
               "connect_boot_ms": BASE + (spread if index else 0), "in_game_boot_ms": BASE + 2900}
        if index >= within:
            row["in_game_boot_ms"] = BASE + 3001
        if index >= within + late:
            row.update(failure="game_wire_refusal", in_game_boot_ms=None)
        players.append(row)
    return {"players": players}


def judged(data, requested, mode="burst-full", starts=None, lag=1.0, step=0.0):
    starts = [BASE] * requested if starts is None else starts
    return stage.burst_receipt(mode, data, requested, BASE, starts, [lag], [step])


class BurstTest(unittest.TestCase):
    def test_target_is_95_percent_of_all_requested_players(self):
        met = judged(arrivals(200, 190, late=10), 200)
        self.assertEqual((met["verdict"], met["in_game_within_target"], met["in_game"]),
                         ("target_met", 190, 200))
        self.assertEqual(judged(arrivals(200, 189, late=11), 200)["verdict"], "target_missed")

    def test_one_refusal_fails_even_when_the_rest_is_in_time(self):
        receipt = judged(arrivals(200, 199), 200)
        self.assertEqual((receipt["verdict"], receipt["not_admitted"]), ("target_missed", 1))

    def test_a_player_the_driver_never_reported_is_a_miss(self):
        data = arrivals(20, 20)
        data["players"].pop()
        receipt = judged(data, 20)
        self.assertEqual((receipt["verdict"], receipt["not_admitted"]), ("target_missed", 1))
        self.assertIsNone(receipt["per_player_burst_to_in_game_ms"][19])

    def test_a_disconnect_after_the_login_fails(self):
        data = arrivals(20, 20)
        data["players"][3]["failure"] = "pre_measurement_disconnect"
        receipt = judged(data, 20)
        self.assertEqual((receipt["verdict"], receipt["disconnects"]), ("target_missed", 1))

    def test_a_slow_generator_is_neither_pass_nor_fail(self):
        good = arrivals(20, 20)
        self.assertEqual(judged(good, 20, starts=[BASE] * 19 + [BASE + 100])["verdict"], "target_met")
        for change in ({"starts": [BASE] * 19 + [BASE + 101]}, {"lag": 100.5}, {"step": 5.5},
                       {"starts": [BASE] * 19}):
            with self.subTest(change=change):
                self.assertEqual(judged(good, 20, **change)["verdict"], "invalid_generator")
        early = arrivals(20, 20)
        early["players"][0]["in_game_boot_ms"] = BASE - 50
        self.assertEqual(judged(early, 20)["verdict"], "invalid_generator")

    def test_burst_game_starts_with_its_first_connect(self):
        data = arrivals(20, 20)
        for player in data["players"]:
            player["connect_boot_ms"] += 10_000
            player["in_game_boot_ms"] += 10_000
        receipt = judged(data, 20, mode="burst-game")
        self.assertEqual(receipt["verdict"], "target_met")
        self.assertEqual(receipt["burst_to_in_game_ms"]["max"], 2900)
        self.assertEqual(receipt["burst_to_grant_ready_ms"], {"count": 0})
        self.assertEqual(judged(arrivals(20, 20, spread=101), 20, mode="burst-game")["verdict"],
                         "invalid_generator")

    def test_percentile_edges(self):
        self.assertEqual(stage.percentiles([]), {"count": 0})
        for count, p50, p95, p99 in ((1, 1, 1, 1), (19, 10, 19, 19), (20, 10, 19, 20),
                                     (200, 100, 190, 198)):
            with self.subTest(count=count):
                self.assertEqual(stage.percentiles(range(count, 0, -1)),
                                 {"count": count, "p50": p50, "p95": p95, "p99": p99, "max": count})

    def test_malformed_player_rows_are_refused(self):
        for change in ({"index": 0}, {"index": 20}, {"index": True}, {"in_game_boot_ms": "soon"},
                       {"connect_boot_ms": float("nan")}):
            data = arrivals(20, 20)
            data["players"][1].update(change)
            with self.subTest(change=change), self.assertRaises(stage.Refused):
                judged(data, 20)

    def test_barrier_releases_nobody_before_the_last_player_waits(self):
        lock, waiting, seen = Lock(), [0], []
        wait = stage.Barrier.wait

        def late_wait(barrier, timeout=None):
            with lock:
                waiting[0] += 1
                last = waiting[0] == 20
            if last:
                time.sleep(0.05)
            return wait(barrier, timeout)

        def work(index):
            seen.append(waiting[0])
            return "issued"

        with mock.patch.object(stage.Barrier, "wait", late_wait):
            released, starts, results = stage.release_together(20, work, Event())
        self.assertEqual(seen, [20] * 20)
        self.assertEqual(results, ["issued"] * 20)
        self.assertGreaterEqual(min(starts), released)

    def test_a_failing_player_does_not_hold_back_the_others(self):
        def work(index):
            if index == 3:
                raise stage.Refused("ticket", 429)
            if index == 4:
                raise ValueError("private text")
            return "issued"

        _, _, results = stage.release_together(6, work, Event())
        self.assertEqual(results, ["issued"] * 3 + ["ticket:429", "fixture_or_response_invalid", "issued"])

    def test_expired_token_and_old_grant_stop_with_their_codes(self):
        def prepared(left):
            return [(None, "token", (1800, 1000 + left)), (None, "token", (1800, 2000))]

        stage.check_token_lifetimes(prepared(30), 1000)
        with self.assertRaises(stage.Refused) as stopped:
            stage.check_token_lifetimes(prepared(29), 1000)
        self.assertEqual(stopped.exception.label, "access_token_expired_before_burst")
        stage.check_grant_ages([80, 100], 100)
        with self.assertRaises(stage.Refused) as stopped:
            stage.check_grant_ages([79, 100], 100)
        self.assertEqual(stopped.exception.label, "grant_too_old_for_burst")

    def test_platform_budget_stops_before_any_request(self):
        args = SimpleNamespace(stage=200, platform_admission_budget=120)
        with mock.patch.object(stage, "fixture_inputs") as inputs, \
                self.assertRaises(stage.Refused) as stopped:
            stage.run_burst(args)
        inputs.assert_not_called()
        self.assertEqual(stopped.exception.label, "platform_admission_budget_below_players")

    def test_each_player_has_its_own_benchmark_address(self):
        sources = [stage.player_source(index) for index in range(1500)]
        self.assertEqual(len(set(sources)), 1500)
        self.assertTrue(all(source.startswith("198.18.") for source in sources))
        self.assertTrue(all(0 < int(part) < 255 for source in sources for part in source.split(".")[3:]))

    def test_lag_is_judged_only_during_the_logins(self):
        probe = stage.LagProbe()
        probe.late = [(9.0, 400.0), (10.5, 7.0), (12.0, 3.0), (60.0, 900.0)]
        self.assertEqual(probe.worst_ms(10.0, 12.0), 7.0)
        # A stall that began during the logins counts, also when it ended long after them.
        probe.late.append((13.0, 1500.0))
        self.assertEqual(probe.worst_ms(10.0, 12.0), 1500.0)


FAKE_DRIVER = """#!/usr/bin/env python3
import json, pathlib, sys, time
config = json.loads(pathlib.Path(sys.argv[2]).read_text())
pathlib.Path(config["ready_file"]).write_text("")
if "start_file" in config:
    while not pathlib.Path(config["start_file"]).exists():
        time.sleep(0.001)
players = []
for index, player in enumerate(config["players"]):
    grant = pathlib.Path(player["grant_file"])
    while not grant.exists():
        time.sleep(0.001)
    row = {"index": index, "failure": None, "grant_ready_boot_ms": time.clock_gettime(time.CLOCK_BOOTTIME) * 1000,
           "connect_boot_ms": time.clock_gettime(time.CLOCK_BOOTTIME) * 1000, "in_game_boot_ms": time.clock_gettime(time.CLOCK_BOOTTIME) * 1000 + 5}
    if not grant.read_text():
        row.update(failure="malformed_grant_file", connect_boot_ms=None, in_game_boot_ms=None)
    row["leak"] = grant.read_text()
    players.append(row)
n, failed = len(players), sum(p["failure"] is not None for p in players)
print(json.dumps({"target": n, "admitted": n - failed, "min_concurrent_admitted": n if not failed else 0,
    "measured_seconds": config["measured_seconds"], "unexpected_disconnects": 0,
    "admission_failures": failed, "failed_players": failed, "burst_scheduler_lag_max_ms": 0.5,
    "clock_step_ms": 0.0, "accepted_steps_by_player": [1] * n, "accepted_step_latency_ms": [1.0] * n,
    "server_pacing_ms": [1] * n, "players": players, "passed": not failed}))
print("SECRET-GRANT", file=sys.stderr)
sys.exit(1 if failed else 0)
"""


class BurstRunTest(unittest.TestCase):
    """The whole burst with a stand-in driver and without network."""

    def burst(self, mode, issue):
        with tempfile.TemporaryDirectory() as work:
            driver = Path(work) / "driver"
            driver.write_text(FAKE_DRIVER)
            driver.chmod(0o700)
            accounts = [{"characterId": f"private-{i}"} for i in range(10)]
            args = SimpleNamespace(
                stage=10, platform_admission_budget=120, work=Path(work), driver=driver,
                start_mode=mode, admission_timeout=30, auth_spacing_ms=3300, auth_workers=4,
                source_per_player=True, measured_seconds=10, step_delay_ms=250)
            out, err = io.StringIO(), io.StringIO()
            with mock.patch.object(stage, "fixture_inputs",
                                   return_value=((None, None, None, None, 1), accounts, "client")), \
                    mock.patch.object(stage, "signed_in", return_value=(
                        None, "SECRET-TOKEN", (1800, time.monotonic() + 1800))), \
                    mock.patch.object(stage, "issue_grant", side_effect=issue), \
                    contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                try:
                    code = stage.run_burst(args)
                except stage.Refused as failure:
                    code = failure.label
            self.assertEqual(os.listdir(work), ["driver"])
            text = out.getvalue() + err.getvalue() + str(code)
            for private in ("SECRET", "private-", work):
                self.assertNotIn(private, text)
            return code, json.loads(out.getvalue()) if out.getvalue() else None

    def test_both_modes_report_every_player(self):
        for mode in ("burst-full", "burst-game"):
            with self.subTest(mode=mode):
                _, receipt = self.burst(mode, lambda *_: "SECRET-GRANT")
                burst = receipt["burst"]
                self.assertEqual((burst["start_mode"], burst["requested"], burst["in_game"]), (mode, 10, 10))
                self.assertEqual(burst["burst_to_in_game_ms"]["count"], 10)
                self.assertEqual(burst["access_token_expires_in_s"], 1800)
                self.assertNotEqual(burst["verdict"], "target_missed")
                self.assertNotIn("players", receipt)

    def failing(self):
        def issue(_session, _access, account, _fixture):
            if account["characterId"] == "private-4":
                raise stage.Refused("gateway", 429)
            return "SECRET-GRANT"
        return issue

    def test_full_burst_reports_a_player_that_got_no_grant(self):
        code, receipt = self.burst("burst-full", self.failing())
        self.assertEqual(code, 1)
        self.assertEqual(receipt["burst"]["issuance"], {"issued": 9, "gateway:429": 1})
        self.assertEqual(receipt["burst"]["not_admitted"], 1)

    def test_game_burst_does_not_start_without_every_grant(self):
        code, receipt = self.burst("burst-game", self.failing())
        self.assertEqual((code, receipt), ("grant_missing_before_burst", None))


if __name__ == "__main__":
    unittest.main()
