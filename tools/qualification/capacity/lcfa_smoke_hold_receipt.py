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
stage_not_started stock_survival_end_unproven unexpected_disconnect liveness_error task_aborted game_connect_timeout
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
    if role not in ("smoke", "stationary-ten", "survival-120"):
        raise ValueError("unexpected proof scope")
    count, duration = (1, 120) if role == "survival-120" else ((1, 20) if role == "smoke" else (10, 0))
    expected = {"target": count, "admitted": count, "min_concurrent_admitted": count, "measured_seconds": duration,
                "unexpected_disconnects": 0, "admission_failures": 0, "failed_players": 0}
    passed = (raw.get("passed") is True and rc == 0 and lcfa and bool(phases) and phases[-1]["phase"] == "ready"
              and all(type(raw.get(k)) is int and raw[k] == v for k, v in expected.items()))
    if role in ("smoke", "survival-120"):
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
    if role == "survival-120":
        passed = passed and raw.get("stock_survival_end_accepted") is True
    if not passed and not failures:
        failures["runner_timeout" if rc in (124, 137) else
                 "setup_incomplete" if not phases or phases[-1]["phase"] != "ready" else
                 "lcfa_probe_incomplete" if not lcfa else "native_proof_incomplete"] = 1
    counts = bounded_counts(raw, {"target", "admitted", "min_concurrent_admitted",
                                   "unexpected_disconnects", "admission_failures", "failed_players",
                                   "warmup_accepted_steps", "native_accepted_before_failure"}.__contains__)
    if type(raw.get("measured_seconds")) is int and raw["measured_seconds"] in (0, 20, 120):
        counts["measured_seconds"] = raw["measured_seconds"]
    if role in ("smoke", "survival-120"):
        # The closed driver report exposes accepted Moved replies, not attempts
        # or all replies; missing/malformed observations are not zero.
        counts["measured_accepted_steps"] = (
            accepted[0] if raw.get("scenario") == "movement" and isinstance(accepted, list)
            and len(accepted) == 1 and type(accepted[0]) is int and 0 <= accepted[0] <= 10000
            else None
        )
    if role == "survival-120":
        counts["terminal_accepted_step"] = int(raw.get("stock_survival_end_accepted") is True)
    return {"scenario": {"smoke": "one_player_join_movement_smoke",
                         "survival-120": "one_player_stock_survival_only",
                         "stationary-ten": "stationary_native_ten"}[role],
            "throughput_measured": False, "passed": passed, "lcfa_prepost_valid": lcfa,
            "runner_exit_code": rc, "last_setup": phases[-1] if phases else None, "observed_counts": counts,
            "fresh_stationary_proof": observed[0] if observed else None, "failure_counts": failures,
            "failed_issuance": issuance, "native_wire_refusal_counts": wire}


FIXTURE_EXACT = {
    "requires the owning disposable full-stack Compose run": "fixture_scope",
    "capacity fixtures require the canonical full-stack Compose command": "fixture_compose_command",
    "unexpected disposable Platform database": "fixture_database",
    "fixture requires one running container per service": "fixture_services_running",
    "fixture container ownership mismatch": "fixture_container_owner",
    "fixture lock ownership mismatch": "fixture_lock_owner",
    "unsafe fixture file ownership or mode": "fixture_file_mode",
    "invalid fixture UUID": "fixture_value_invalid",
    "Platform account seed response mismatch": "platform_account_response",
    "Platform bootstrap-intent binding mismatch": "platform_intent_binding",
    "Platform account returned invalid JSON": "platform_account_response",
    "Platform account returned unexpected data": "platform_account_response",
    "Platform bootstrap-intent returned invalid JSON": "platform_intent_response",
    "Platform bootstrap-intent returned unexpected data": "platform_intent_response",
    "non-unique or unrequested Game character inventory row": "game_inventory_shape",
    "Game inventory does not contain one unique character per fixture account": "game_inventory_shape",
}
FIXTURE_COMMANDS = {
    "fixture service check": "fixture_service_lookup",
    "fixture owner check": "fixture_owner_lookup",
    "fixture lock check": "fixture_lock_lookup",
    "Platform disposable database check": "platform_database_probe",
    "Platform account seed": "platform_account_seed",
    "Platform bootstrap-intent seed": "platform_intent_seed",
    "Game character bootstrap": "game_character_bootstrap",
    "Game read-only character inventory": "game_inventory_read",
}

def private_tail(path, size=32768):
    try:
        with path.open("rb") as handle:
            handle.seek(0, 2)
            offset = max(0, handle.tell() - size)
            handle.seek(offset)
            return handle.read(size)
    except OSError:
        return b""


def fixture_observation(raw):
    # The fixture already collapses the private subprocess output into a fixed
    # diagnostic. Only those literal strings (plus a bounded exit status) leave CI.
    result = None
    for line in raw.decode("ascii", errors="replace").splitlines():
        if not line.startswith("capacity_fixtures_failed: ") or len(line) > 160:
            continue
        reason = line.removeprefix("capacity_fixtures_failed: ")
        if reason in FIXTURE_EXACT:
            result = {"code": FIXTURE_EXACT[reason]}
            continue
        m = re.fullmatch(r"(.{1,80}) (?:did not complete|failed \(exit ([0-9]{1,3})\))", reason)
        if m and m[1] in FIXTURE_COMMANDS:
            result = {"code": FIXTURE_COMMANDS[m[1]]}
            if m[2] is None:
                result["kind"] = "did_not_complete"
            else:
                status = int(m[2])
                result["kind"] = "nonzero_exit"
                if 1 <= status <= 255:
                    result["exit_code"] = status
        else:
            result = {"code": "unclassified_fixture_failure"}
    return result or {"code": "fixture_failure_marker_absent"}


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
        smoke_receipt = derive("smoke", 0, True, smoke, b"", b"ready 73")
        assert smoke_receipt["passed"] and smoke_receipt["observed_counts"]["measured_accepted_steps"] == 15
        failed_receipt = derive("smoke", 1, True, dict(smoke, accepted_steps_by_player=[0]), b"", b"ready 73")
        assert not failed_receipt["passed"] and failed_receipt["observed_counts"]["measured_accepted_steps"] == 0
        assert derive("smoke", 1, True, {}, b"", b"ready 73")["observed_counts"]["measured_accepted_steps"] is None
        assert not derive("smoke", 0, False, smoke, b"", b"ready 73")["passed"]
        assert not derive("smoke", 0, True, dict(smoke, accepted_steps_by_player=[0]), b"", b"ready 73")["passed"]
        survival = dict(smoke, measured_seconds=120, stock_survival_end_accepted=True)
        args = (0, True)
        assert derive("survival-120", *args, survival, b"", b"ready 73")["passed"]
        for invalid in (dict(survival, stock_survival_end_accepted=False),
                        dict(survival, stock_survival_end_accepted=1),
                        dict(survival, measured_seconds=119),
                        dict(survival, unexpected_disconnects=1), smoke):
            assert not derive("survival-120", *args, invalid, b"", b"ready 73")["passed"]
        assert fixture_observation(b"capacity_fixtures_failed: Game character bootstrap failed (exit 6)\n") == {
            "code": "game_character_bootstrap", "kind": "nonzero_exit", "exit_code": 6}
        assert fixture_observation(b"capacity_fixtures_failed: Platform bootstrap-intent seed did not complete") == {
            "code": "platform_intent_seed", "kind": "did_not_complete"}
        assert fixture_observation(b"capacity_fixtures_failed: requires the owning disposable full-stack Compose run") == {
            "code": "fixture_scope"}
        assert fixture_observation(b"capacity_fixtures_failed: Game character bootstrap failed (exit 6) token private") == {
            "code": "unclassified_fixture_failure"}
        assert fixture_observation(b"anything private\n") == {"code": "fixture_failure_marker_absent"}
        print("LCFA successor aggregate receipt self-tests passed")
        return 0
    role, rc, lcfa, private, destination = sys.argv[1], int(sys.argv[2]), sys.argv[3] == "1", Path(sys.argv[4]), Path(sys.argv[5])
    report = derive(role, rc, lcfa, obj(bounded_file(private / "stage.json")),
                    bounded_file(private / "stage.err"), bounded_file(private / "setup.txt", 4096))
    if (not report["passed"] and report["last_setup"]
            and report["last_setup"]["phase"] == "fixture_provision"):
        report["fixture_failure"] = fixture_observation(private_tail(private / "setup.log"))
    report["provenance"] = {key.lower(): os.environ[key] for key in (
        "GITHUB_SHA", "APPROVED_PREDECESSOR", "GAME_SOURCE_SHA", "GAME_PLATFORM_REF",
        "CLIENT_SHA", "ASSETS_SHA", "LCFA_TEST_BINARY_SHA")}
    destination.write_text(json.dumps(report, indent=2) + "\n")
    print("LCFA smoke/hold", role, "PASS" if report["passed"] else "FAIL", report["observed_counts"],
          report["failure_counts"], report["failed_issuance"], report.get("fixture_failure"))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
