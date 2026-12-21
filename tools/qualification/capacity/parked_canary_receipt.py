"""Emit only closed aggregate evidence from a bounded hosted parking canary."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sys

from stage import Refused, checked_parking_reply

PLAN_SHA = "3db623fb5a7fb6bb260f21786e3ce19c8dbb0d035db2695fdef7701ef5ecf4f2"
HOLD_SECONDS = 30
CODES = set("""
parking_driver_exited_before_receipt parked_receipt_size parked_receipt_mismatch
parking_enrollment_deadline ramp_or_stage_issuance_incomplete parking_final_receipt_incomplete
ramp_gate_deadline ramp_driver_exited_before_gate ramp_receipt_incomplete
ramp_receipt_marks ramp_receipt_progress_mismatch ramp_receipt_hold
parking_deadline parking_map_missing parking_map_lane_unverified parking_step_error
parking_step_refused parking_position_mismatch parking_liveness_error parking_disconnect
parking_pacing_capability_missing parking_pacing_receipt_missing
parking_transit_order_violation parking_progress_write_failed parking_cleanup_logout_unconfirmed
newhaven_entry_wrong_bundle newhaven_entry_wrong_spawn newhaven_entry_step_refused
newhaven_entry_position_mismatch newhaven_entry_step_blocked newhaven_entry_step_too_early
newhaven_entry_step_rejected newhaven_entry_step_status_mismatch newhaven_entry_wire_refused
newhaven_entry_map_resynchronized newhaven_entry_step_transport_or_protocol
newhaven_entry_deadline newhaven_entry_liveness
game_bootstrap_join_unavailable game_admit_timeout game_snapshot_timeout game_unexpected_entry_frame
pre_measurement_disconnect pre_measurement_liveness_error ramp_incomplete_live_cohort
character_roster_empty admission_cancelled_or_deadline fixture_or_response_invalid issued
""".split())
STATUS = re.compile(r"(sign_in|authorize|approve|exchange|roster|ticket|gateway):[45][0-9]{2}\Z")


def bounded_file(p, limit):
    try:
        if p.stat().st_size <= limit:
            return p.read_bytes()
    except OSError:
        pass
    return b""


def obj(raw):
    try:
        value = json.loads(raw)
        return value if isinstance(value, dict) else {}
    except (UnicodeError, ValueError):
        return {}


def ints(data, expected):
    return isinstance(data, dict) and all(type(data.get(k)) is int and data[k] == v for k, v in expected.items())


SETUP_PHASES = set("""
entered images edge_dependencies portal_start portal_login_wait gateway_health_wait
game_start game_assignment_wait game_readiness_wait game_bundle_wait fixture_provision ready
portal_login_timeout gateway_health_timeout game_assignment_timeout game_readiness_timeout game_bundle_timeout
""".split())


def setup_observation(raw):
    latest = None
    for line in raw.splitlines()[:32]:
        parsed = re.fullmatch(rb"([a-z_]{3,30}) ([0-9]{1,5})", line)
        if parsed:
            phase, seconds = parsed[1].decode("ascii"), int(parsed[2])
            if phase in SETUP_PHASES and seconds <= 21600:
                latest = {"last_phase": phase, "elapsed_at_phase_seconds": seconds}
    return latest


def receipt(runner_status, raw, diagnostics, stage_status, approaches, setup_raw=b""):
    stages, observed_marks, failures, issued = [], [], {}, {}
    total = sum(approaches) + 2 * len(approaches)
    for line in diagnostics.decode("utf-8", errors="replace").splitlines():
        if line.startswith("capacity: ") and line[10:] in CODES:
            failures[line[10:]] = failures.get(line[10:], 0) + 1
        decoded = obj(line)
        if "parking_progress" in decoded:
            row = decoded["parking_progress"]
            index = row.get("index") if isinstance(row, dict) else None
            expected = {"index": index, "entry_steps": 5, "reciprocal_steps": 2}
            if type(index) is int and 0 <= index < 2:
                expected["approach_steps"] = approaches[index]
                if ints(row, expected):
                    stages.append(["parked", index + 1])
                else:
                    stages.append(["invalid", 0])
            else:
                stages.append(["invalid", 0])
        if "native_ramp_milestone" in decoded:
            row = decoded["native_ramp_milestone"]
            n = row.get("threshold") if isinstance(row, dict) else None
            if type(n) is int and n in (1, 2):
                closed = {"threshold": n, "held_seconds": HOLD_SECONDS, "continuously_connected": n,
                          "route_bound_snapshots": n, "fresh_probe_acks": n}
                if ints(row, closed):
                    stages.append(["held", n])
                    observed_marks.append(closed)
                else:
                    stages.append(["invalid", 0])
            else:
                stages.append(["invalid", 0])
        row = decoded.get("issuance")
        if isinstance(row, dict):
            for k, v in row.items():
                if isinstance(k, str) and (k in CODES or STATUS.fullmatch(k)) and type(v) is int and 0 <= v <= 2:
                    issued[k] = min(2, issued.get(k, 0) + v)
    row = raw.get("player_failure_counts")
    if isinstance(row, dict):
        for k, v in row.items():
            if k in CODES and type(v) is int and 1 <= v <= 2:
                failures[k] = min(2, failures.get(k, 0) + v)
    phase = re.search(rb"(?m)^phase=(setup|setup_failed|stage)$", stage_status)
    stage_phase = phase[1].decode() if phase else "runner_not_started"
    if runner_status in (124, 137):
        failures["runner_timeout_or_killed"] = 1
    elif stage_phase != "stage":
        failures[stage_phase] = 1
    expected = {"target": 2, "admitted": 2, "min_concurrent_admitted": 2, "measured_seconds": 0,
                "unexpected_disconnects": 0, "admission_failures": 0, "failed_players": 0,
                "newhaven_entry_steps_verified": 10, "parking_players_verified": 2,
                "parking_steps_verified": total, "clean_logout_count": 2}
    counts = {k: raw[k] for k, maxv in expected.items()
              if type(raw.get(k)) is int and 0 <= raw[k] <= max(2, maxv)}
    complete = (runner_status == 0 and stage_phase == "stage"
                and raw.get("scenario") == "native_login_ramp" and raw.get("passed") is True
                and ints(raw, expected)
                and stages == [["parked", 1], ["held", 1], ["parked", 2], ["held", 2]]
                and raw.get("native_ramp_marks") == observed_marks)
    # Revalidate the closed Rust/Python diagnostic at the final artifact boundary.
    parking_last_replies = []
    replies = raw.get("parking_last_replies")
    if isinstance(replies, list) and len(replies) <= 2:
        for row in replies:
            try:
                parking_last_replies.append(checked_parking_reply(row))
            except Refused:
                pass
    if not complete and not failures:
        failures["parking_canary_proof_incomplete"] = 1
    return {"scenario": "serial_parked_canary", "passed": complete, "runner_exit_code": runner_status,
            "observed_counts": counts, "observed_gates": stages[:8], "live_hold_proofs": observed_marks[:2],
            "failure_counts": failures, "failed_issuance": issued, "measured_gameplay": False,
            "parking_last_replies": parking_last_replies,
            "setup_observation": setup_observation(setup_raw)}


def self_test():
    assert setup_observation(b'entered 0\nfixture_provision 41\n/path 43\nready 99999\n') == {
        'last_phase': 'fixture_provision', 'elapsed_at_phase_seconds': 41}
    assert setup_observation(b'game_assignment_timeout 123\n') == {
        'last_phase': 'game_assignment_timeout', 'elapsed_at_phase_seconds': 123}
    assert setup_observation(b'unknown 6\n') is None
    good = {"step_index": 7, "direction": "east", "disposition": "busy",
            "latency_ms": 123, "server_wait_ms": 0, "previous_accepted_wait_ms": 400}
    assert checked_parking_reply(good) == good
    bad = [dict(good, raw_payload="private"), dict(good, step_index=True),
           dict(good, direction="diagonal"), dict(good, disposition="unknown"),
           dict(good, server_wait_ms=-1)]
    for invalid in bad:
        report = receipt(1, {"parking_last_replies": [good, invalid]}, b"", b"phase=stage\n", [196, 194])
        assert report["parking_last_replies"] == [good]
    marker = lambda n: {"threshold": n, "held_seconds": 30, "continuously_connected": n,
                        "route_bound_snapshots": n, "fresh_probe_acks": n}
    coords = "never-output-this"
    raw = {"scenario": "native_login_ramp", "passed": True, "target": 2, "admitted": 2,
           "min_concurrent_admitted": 2, "measured_seconds": 0, "unexpected_disconnects": 0,
           "admission_failures": 0, "failed_players": 0, "newhaven_entry_steps_verified": 10,
           "parking_players_verified": 2, "parking_steps_verified": 394, "clean_logout_count": 2,
           "native_ramp_marks": [marker(1), marker(2)], "untrusted_raw": coords}
    park = lambda n, k: {"parking_progress": {"index": n, "entry_steps": 5, "approach_steps": k,
                                             "reciprocal_steps": 2, "untrusted_raw": coords}}
    lines = [park(0, 196), {"native_ramp_milestone": marker(1)},
             park(1, 194), {"native_ramp_milestone": marker(2)}]
    pack = lambda xs: "\n".join(map(json.dumps, xs)).encode()
    got = receipt(0, raw, pack(lines), b"phase=stage\n", [196, 194])
    assert got["passed"] and coords not in json.dumps(got)
    for bad in ([], [lines[0], lines[2], lines[1], lines[3]], lines[:-1]):
        assert not receipt(0, raw, pack(bad), b"phase=stage\n", [196, 194])["passed"]
    assert not receipt(1, raw, pack(lines), b"phase=stage\n", [196, 194])["passed"]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("runner_status", type=int, nargs="?")
    parser.add_argument("private", type=Path, nargs="?")
    parser.add_argument("public_report", type=Path, nargs="?")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        print("closed parked receipt self-test passed")
        return 0
    private = args.private
    plan_raw = bounded_file(private / "plan.json", 786432)
    if hashlib.sha256(plan_raw).hexdigest() != PLAN_SHA:
        raise SystemExit("parked report refused: exact plan missing")
    approaches = [len(row["approach"]) for row in json.loads(plan_raw)["lanes"][:2]]
    report = receipt(args.runner_status, obj(bounded_file(private / "stage.json", 65536)),
                     bounded_file(private / "stage-diagnostics.txt", 65536),
                     bounded_file(private / "result.txt", 4096), approaches,
                     bounded_file(private / "setup-phase.txt", 4096))
    report["provenance"] = {name.lower(): os.environ[name] for name in (
        "GITHUB_SHA", "CANARY_PARENT", "GAME_SOURCE_SHA", "GAME_PLATFORM_REF",
        "WORLD_BUNDLE_SHA", "STOCK_ARCHIVE_SHA", "CANARY_BINARY_SHA",
    )}
    args.public_report.write_text(json.dumps(report, indent=2) + "\n")
    print("Newhaven 1-to-2 parked canary:", "PASS" if report["passed"] else "FAIL",
          report["observed_counts"], report["failure_counts"], report["failed_issuance"])
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
