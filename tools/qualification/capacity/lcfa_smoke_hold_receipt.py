"""Closed aggregate receipts for the successor smoke and stationary ten fixture."""
import json
import os
from pathlib import Path
import re
import sys

SETUP = set("""
entered images edge_dependencies portal_start portal_login_wait gateway_health_wait
game_start game_assignment_wait game_readiness_wait game_bundle_wait fixture_provision ready
portal_login_timeout gateway_health_timeout game_assignment_timeout game_readiness_timeout game_bundle_timeout
""".split())
FAILURES = set("""
grant_deadline malformed_grant_file grant_file_unreadable admission_failed admission_deadline
stage_not_started unexpected_disconnect liveness_error task_aborted game_connect_timeout
game_connect_io game_tls game_tls_server_name game_alpn game_wire_refusal
game_premium_required game_snapshot_timeout game_admit_timeout game_snapshot_io
game_admit_io game_unexpected_entry_frame game_snapshot_invalid game_admit_protocol
game_bootstrap_join_unavailable pre_measurement_disconnect pre_measurement_liveness_error
ramp_wrong_server_route ramp_unexpected_extra_player ramp_fresh_probe_missing
ramp_native_prefix_mismatch ramp_progress_write_failed ramp_incomplete_live_cohort
ramp_driver_exited_before_gate ramp_gate_deadline ramp_or_stage_issuance_incomplete
ramp_receipt_incomplete ramp_receipt_marks ramp_receipt_hold ramp_receipt_progress_mismatch
""".split())
ISSUANCE = {"issued", "admission_cancelled_or_deadline", "character_roster_empty", "fixture_or_response_invalid"}
STATUS = re.compile(r"(sign_in|authorize|approve|exchange|roster|ticket|gateway):[45][0-9]{2}\Z")


def bounded_file(path, limit=65536):
    try:
        if path.stat().st_size <= limit:
            return path.read_bytes()
    except OSError:
        pass
    return b""


def obj(content):
    try:
        v = json.loads(content)
        return v if isinstance(v, dict) else {}
    except (UnicodeError, ValueError):
        return {}


def bounded_counts(row, allowed):
    if not isinstance(row, dict):
        return {}
    return {k: v for k, v in row.items()
            if isinstance(k, str) and allowed(k) and type(v) is int and 0 <= v <= 10}


def derive(role, rc, lcfa, raw, stderr, setup):
    phases, issuance, reasons, observed = [], {}, {}, []
    for line in setup.decode("ascii", errors="replace").splitlines()[:32]:
        m = re.fullmatch(r"([a-z_]{3,30}) ([0-9]{1,5})", line)
        if m and m[1] in SETUP and int(m[2]) <= 21600:
            phases.append({"phase": m[1], "elapsed_seconds": int(m[2])})
    gate = {"threshold": 10, "held_seconds": 30, "continuously_connected": 10,
            "route_bound_snapshots": 10, "fresh_probe_acks": 10}
    for line in stderr.decode("ascii", errors="replace").splitlines():
        if line.startswith("capacity: ") and line[10:] in FAILURES:
            reasons[line[10:]] = 1
        data = obj(line)
        issuance.update(bounded_counts(data.get("issuance"), lambda k: k in ISSUANCE or bool(STATUS.fullmatch(k))))
        if "native_ramp_milestone" in data:
            row = data["native_ramp_milestone"]
            if isinstance(row, dict) and row == gate and all(type(v) is int for v in row.values()):
                observed.append(gate)
    failures = bounded_counts(raw.get("player_failure_counts"), FAILURES.__contains__)
    failures.update(reasons)
    wire = bounded_counts(raw.get("native_wire_refusal_counts"),
                          lambda k: bool(re.fullmatch(r"[0-9]{4}", k)) and 1000 <= int(k) <= 1299)
    if role not in ("smoke", "stationary-ten"):
        raise ValueError("unexpected proof scope")
    count, duration = (1, 20) if role == "smoke" else (10, 0)
    expected = {"target": count, "admitted": count, "min_concurrent_admitted": count, "measured_seconds": duration,
                "unexpected_disconnects": 0, "admission_failures": 0, "failed_players": 0}
    passed = (raw.get("passed") is True and rc == 0 and lcfa and bool(phases) and phases[-1]["phase"] == "ready"
              and all(type(raw.get(k)) is int and raw[k] == v for k, v in expected.items()))
    if role == "smoke":
        accepted = raw.get("accepted_steps_by_player")
        passed = (passed and raw.get("scenario") == "movement" and isinstance(accepted, list)
                  and len(accepted) == 1 and type(accepted[0]) is int and accepted[0] > 0)
    else:
        moves = raw.get("accepted_steps_by_player")
        passed = (passed and raw.get("scenario") == "native_login_ramp" and observed == [gate]
                  and raw.get("native_ramp_marks") == [gate]
                  and isinstance(moves, list) and len(moves) == 10 and all(type(v) is int and v == 0 for v in moves)
                  and type(raw.get("warmup_accepted_steps")) is int and raw["warmup_accepted_steps"] == 0
                  and raw.get("accepted_step_latency_ms") == [] and raw.get("server_pacing_ms") == [])
    if not passed and not failures:
        failures["runner_timeout" if rc in (124, 137) else
                 "setup_incomplete" if not phases or phases[-1]["phase"] != "ready" else
                 "lcfa_probe_incomplete" if not lcfa else "native_proof_incomplete"] = 1
    counts = bounded_counts(raw, {"target", "admitted", "min_concurrent_admitted",
                                   "unexpected_disconnects", "admission_failures", "failed_players",
                                   "warmup_accepted_steps", "native_accepted_before_failure"}.__contains__)
    if type(raw.get("measured_seconds")) is int and raw["measured_seconds"] in (0, 20):
        counts["measured_seconds"] = raw["measured_seconds"]
    return {"scenario": "one_player_join_movement_smoke" if role == "smoke" else "stationary_native_ten",
            "throughput_measured": False, "passed": passed, "lcfa_prepost_valid": lcfa,
            "runner_exit_code": rc, "last_setup": phases[-1] if phases else None, "observed_counts": counts,
            "fresh_stationary_proof": observed[0] if observed else None, "failure_counts": failures,
            "failed_issuance": issuance, "native_wire_refusal_counts": wire}


def main():
    if sys.argv[1:] == ["--self-test"]:
        gate = {"threshold": 10, "held_seconds": 30, "continuously_connected": 10,
                "route_bound_snapshots": 10, "fresh_probe_acks": 10}
        raw = dict(scenario="native_login_ramp", passed=True, target=10, admitted=10,
                   min_concurrent_admitted=10, measured_seconds=0, unexpected_disconnects=0,
                   admission_failures=0, failed_players=0, warmup_accepted_steps=0,
                   native_ramp_marks=[gate], accepted_steps_by_player=[0]*10,
                   accepted_step_latency_ms=[], server_pacing_ms=[], trace="private")
        event = json.dumps({"native_ramp_milestone": gate}).encode()
        good = derive("stationary-ten", 0, True, raw, event, b"entered 0\nready 73")
        assert good["passed"] and "private" not in json.dumps(good)
        assert not derive("stationary-ten", 0, True, raw, event, b"entered 0")["passed"]
        assert not derive("stationary-ten", 0, True, raw, b"", b"ready 73")["passed"]
        assert not derive("stationary-ten", 0, True, dict(raw, warmup_accepted_steps=1), event, b"ready 73")["passed"]
        smoke = dict(raw, target=1, admitted=1, min_concurrent_admitted=1, measured_seconds=20,
                     scenario="movement", accepted_steps_by_player=[15])
        assert derive("smoke", 0, True, smoke, b"", b"ready 73")["passed"]
        assert not derive("smoke", 0, False, smoke, b"", b"ready 73")["passed"]
        assert not derive("smoke", 0, True, dict(smoke, accepted_steps_by_player=[0]), b"", b"ready 73")["passed"]
        print("LCFA successor aggregate receipt self-tests passed")
        return 0
    role, rc, lcfa, private, destination = sys.argv[1], int(sys.argv[2]), sys.argv[3] == "1", Path(sys.argv[4]), Path(sys.argv[5])
    report = derive(role, rc, lcfa, obj(bounded_file(private / "stage.json")),
                    bounded_file(private / "stage.err"), bounded_file(private / "setup.txt", 4096))
    report["provenance"] = {key.lower(): os.environ[key] for key in (
        "GITHUB_SHA", "APPROVED_PREDECESSOR", "GAME_SOURCE_SHA", "GAME_PLATFORM_REF",
        "CLIENT_SHA", "ASSETS_SHA", "LCFA_TEST_BINARY_SHA")}
    destination.write_text(json.dumps(report, indent=2) + "\n")
    print("LCFA smoke/hold", role, "PASS" if report["passed"] else "FAIL", report["observed_counts"],
          report["failure_counts"], report["failed_issuance"])
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
