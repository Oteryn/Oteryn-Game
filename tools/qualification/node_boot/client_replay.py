#!/usr/bin/env python3
"""Gate node boot's selected client rows on their fresh Rust replays."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[3]
PHASES = ROOT / "apps/game-server/src/qualification/client_phases"
ROW = re.compile(
    r'e2e_row_selected\((\d+)\)\s*\{\s*(?://[^\n]*\n\s*)*(?:verdict::indexed\(\s*"([A-Za-z0-9]+\.(?:full|client))"'
    r'|(\w+::\w+)\(clients\))'
)
# These older indexed call sites invoke their reporters directly.
LEGACY_REPORTERS = {
    "full_e2ef19::run_packet": "S04b.full",
    "full_e2ef18::run_packet": "C14.full",
    "full_e2ef20::run_packet": "E02.full",
    "client_row_c07::run_client_packet": "C07.client",
}
SERVER_ROW = re.compile(
    r"^SEAM_EVIDENCE (e2e_all|e2e_capture) scenario=([A-Za-z0-9]+\.(?:full|client)) "
    r"status=(PASS|FAIL|SKIPPED|MISSING-SERVER|MISSING-CLIENT|CAPTURED)(?:\s|$)"
)
PACKAGES = (
    "apps/client", "crates/session", "crates/client-ui", "crates/client-runtime",
    "crates/client-domain", "tools/dev-client",
)


def selected_rows(batch):
    if batch is None:
        source = (PHASES / "e2e_row_batch.rs").read_text()
        default = re.search(r"^const E2E_ROW_BATCH_DEFAULT: \(usize, usize\) = \((\d+), (\d+)\);$",
                            source, re.MULTILINE)
        if default is None:
            raise ValueError("missing E2E_ROW_BATCH_DEFAULT")
        batch = ":".join(default.groups())
    if batch == "all":
        selected = range(2**64)
    elif re.fullmatch(r"\+?[0-9]+:\+?[0-9]+", batch):
        start, length = map(int, batch.split(":"))
        if max(start, length) >= 2**64:
            raise ValueError("invalid OTERYN_E2E_ROW_BATCH")
        selected = range(start, start + length)
    else:
        raise ValueError("invalid OTERYN_E2E_ROW_BATCH")
    source = (PHASES / "world.rs").read_text()
    rows = {
        int(index): scenario or LEGACY_REPORTERS[reporter]
        for index, scenario, reporter in ROW.findall(source)
    }
    if len(rows) != len(re.findall(r"e2e_row_selected\(\d+\)", source)):
        raise RuntimeError("unmapped row selector")
    scenarios = {scenario for index, scenario in rows.items() if index in selected}
    if "C20c.full" in scenarios:
        scenarios.add("C20c.client")
    if "C20b.full" in scenarios:
        scenarios.add("C20b.client")
    return scenarios, set(rows.values())


S04C_ROWS = {"S04c.full", "S04c.client"}
S04C_REPLAY = "evidence=replay:qualification::client_world::client_row_s04c::e2e_s04c_public_channels_and_mute_replay "


def read_verdicts(log):
    verdicts = {}
    for line in log.read_text(errors="replace").splitlines():
        if match := SERVER_ROW.match(line):
            kind, scenario, status = match.groups()
            captures = scenario.endswith(".client") or scenario in S04C_ROWS
            if kind == "e2e_capture" and (not captures or status != "CAPTURED"):
                continue
            if status == "CAPTURED" and not captures:
                continue
            if scenario in S04C_ROWS and status == "PASS" and S04C_REPLAY in line:
                continue
            verdicts.setdefault(scenario, []).append((kind, status))
    return verdicts


def batch_failure(cause, scenario=None):
    detail = f" scenario={scenario}" if scenario else ""
    print(f"NODE_BOOT_ROW_BATCH=FAIL cause={cause}{detail}")
    return 1


def validate_rows(selected, registered, verdicts):
    failed = 0
    for scenario in sorted(selected):
        count = len(verdicts.get(scenario, []))
        if count != 1:
            failed = batch_failure("missing-verdict" if count == 0 else "duplicate-verdict", scenario)
    # A rows-only run has no other journey groups supplying indexed verdicts.
    if os.environ.get("NODE_BOOT_E2E_ONLY", "").strip() == "rows":
        for scenario in sorted((verdicts.keys() & registered) - selected):
            failed = batch_failure("unexpected-verdict", scenario)
    return failed


def capture_names(row, source):
    return set(re.findall(rf'"({row}[-_.][\w.-]+\.(?:bin|txt|json))"', source))


def replay_targets():
    registration = ROOT / "tools/qualification/e2e_all/capture_replays.txt"
    registered = dict(
        line.split() for line in registration.read_text().splitlines()
        if line and not line.startswith("#") and line.split()[0].endswith(".client")
    )
    targets = {}
    for package in PACKAGES:
        for path in (ROOT / package / "src").rglob("*.rs"):
            source = path.read_text()
            if "E2E_ALL_CAPTURE_DIR" not in source:
                continue
            tests = set(re.findall(r"#\[test\]\s*(?:#\[ignore[^\n]*\]\s*)?fn (\w+)\(", source))
            matches = [(row, name) for row, name in registered.items() if name in tests]
            module = path.stem.removesuffix("_tests")
            if module.startswith("e2e_") and len(tests) == 1:
                inferred = module.removeprefix("e2e_")
                if not any(row.lower() == f"{inferred}.client" for row in registered):
                    matches.append((f"{inferred}.client", next(iter(tests))))
            for scenario, test in matches:
                row = scenario.removesuffix(".client").lower()
                targets.setdefault(row, []).append(
                    (f"oteryn-{Path(package).name}", test, capture_names(row, source))
                )
    return targets


def p12c_inline_replay(captures, started_ns, log):
    import hashlib

    marker = re.findall(
        r"^SEAM_EVIDENCE P12C_CLIENT_CAPTURE session=([0-9a-f-]{36}) sha256=([0-9a-f]{64}) ",
        log.read_text(), re.MULTILINE,
    )
    if len(marker) != 1 or started_ns is None:
        return "replay-not-run"
    session, digest = marker[0]
    directory = captures / f"p12c-live-{session}"
    if directory.is_symlink() or not directory.is_dir():
        return "capture-missing"
    try:
        capture, replay = directory / "p12c-capture.json", directory / "p12c-replay.log"
        proof = directory / "p12c-replay.sha256"
        for path in (capture, replay, proof):
            info = path.lstat()
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_mtime_ns <= started_ns:
                return "capture-stale"
        if hashlib.sha256(capture.read_bytes()).hexdigest() != digest:
            return "capture-edited"
        if proof.read_bytes() != (digest + "\n").encode("ascii"):
            return "replay-failed"
        output = replay.read_text()
    except OSError:
        return "capture-missing"
    test = ("play::feature_0097_character_info::protocol::e2e_p12c::"
            "e2e_p12c_replays_paged_summary_and_refused_visible_query")
    counts = re.findall(r"^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored\b",
                        output, re.MULTILINE)
    if counts != [("1", "0")] or output.splitlines().count(f"test {test} ... ok") != 1:
        return "replay-failed"
    return None


def replay_cause(row, package, test, names, captures, started_ns, server, log):
    # Some replays construct filenames from a prefix. Those replays check the
    # individual reads themselves, but still need at least one row-owned file.
    files = set()
    if started_ns is None:
        return "replay-not-run"
    for path in captures.glob(f"{row.lower()}[-_.]*"):
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_mtime_ns <= started_ns:
            return "capture-stale"
        if info.st_size:
            files.add(path.name)
    if not files or not names <= files:
        return "capture-missing"
    if not package or not server:
        return "replay-not-run"

    environment = os.environ.copy()
    test_filter = [test, "--", "--nocapture"]
    if row == "C20b":
        if server not in ([("e2e_capture", "CAPTURED")], [("e2e_all", "CAPTURED")]):
            return "server-failed"
        evidence = re.findall(
            r"^SEAM_EVIDENCE C20b inventory capture session=([0-9a-f-]{36}) "
            r"sequence=0 revision=[1-9][0-9]* domain=[0-9]+ bytes=[1-9][0-9]* (.+)$",
            log.read_text(errors="replace"), re.MULTILINE,
        )
        if len(evidence) != 1:
            return "capture-missing"
        session, hashes = evidence[0]
        recorded = hashes.split()
        observed = {
            f"{name}={hashlib.sha256((captures / name).read_bytes()).hexdigest()}"
            for name in names
        }
        if len(recorded) != len(names) or set(recorded) != observed:
            return "capture-stale"
        environment["OTERYN_C20B_REPLAY_SESSION"] = session
        test_filter = [
            f"play::feature_0004_item_view_move::protocol::e2e_c20b::{test}",
            "--", "--ignored", "--exact", "--nocapture",
        ]

    try:
        result = subprocess.run(
            [os.environ.get("CARGO", "cargo"), "test", "--locked", "-p", package,
             "--lib", *test_filter],
            env=environment,
            cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
    except OSError:
        return "replay-not-run"
    log.with_name(f"{log.stem}-{row}.replay.log").write_text(result.stdout)
    if row == "C20b":
        (captures / "c20b.replay.log").write_text(result.stdout)
        if any(f"{name}={hashlib.sha256((captures / name).read_bytes()).hexdigest()}"
               not in observed for name in names):
            return "capture-stale"
    if result.returncode:
        if re.search(r"^test result: FAILED\.", result.stdout, re.MULTILINE) and (
            "kind: NotFound" in result.stdout or "No such file or directory (os error 2)" in result.stdout
        ):
            return "capture-missing"
        return "replay-failed"

    counts = re.findall(r"^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored\b",
                        result.stdout, re.MULTILINE)
    if not counts or all(passed == "0" for passed, _ in counts):
        return "replay-not-run"
    passed_test = re.search(rf"^test (?:\w+::)*{test} \.\.\. ok$", result.stdout, re.MULTILINE)
    if counts != [("1", "0")] or not passed_test:
        return "replay-failed"
    if len(server) != 1 or server[0] not in {
        ("e2e_all", "PASS"), ("e2e_all", "CAPTURED"), ("e2e_capture", "CAPTURED"),
    }:
        return "server-failed"
    return None


def c20c_replay_cause(captures, started_ns, server):
    if server != [("e2e_all", "PASS")]:
        return "server-failed"
    if started_ns is None:
        return "replay-not-run"
    names = ("c20c-death-protection.bin", "c20c-expected.txt",
             "c20c-binding.txt", "c20c-replay.log")
    for name in names:
        path = captures / name
        try:
            info = path.lstat()
        except FileNotFoundError:
            return "capture-missing"
        if not info.st_size:
            return "capture-missing"
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_mtime_ns <= started_ns:
            return "capture-stale"
    output = (captures / names[-1]).read_text(errors="replace")
    counts = re.findall(r"^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored\b",
                        output, re.MULTILINE)
    test = "play::tests::feature_local_death_respawn::replays_real_death_protection_receipt"
    if counts != [("1", "0")] or output.splitlines().count(f"test {test} ... ok") != 1:
        return "replay-not-run"
    return None


def main(log, batch, validate=False, started=None):
    try:
        selected, registered = selected_rows(batch)
    except ValueError:
        return batch_failure("malformed-batch")
    if not selected:
        return batch_failure("empty-batch")
    server_rows = read_verdicts(log)
    failed = validate_rows(selected, registered, server_rows)
    if validate or failed:
        return failed

    rows = sorted(scenario for scenario in selected if scenario.endswith(".client"))
    capture_dir = os.environ.get("E2E_ALL_CAPTURE_DIR")
    started_ns = started.stat().st_mtime_ns if started and capture_dir else None
    captures = Path(capture_dir or ".")
    if "P12c.full" in selected and "P12c.client" not in selected:
        cause = p12c_inline_replay(captures, started_ns, log)
        if cause:
            return batch_failure(cause, "P12c.full")
    if not rows:
        return 0
    targets = replay_targets()
    failed = "C20c.full" in selected and server_rows["C20c.full"] != [("e2e_all", "PASS")]
    for scenario in rows:
        if scenario == "S04c.client":
            # The stage validates S04c's manifest and runs its two-session replay.
            continue
        # C20c's stage verifies the binding and executes the exact replay before
        # reporting PASS. Publish that result in the format the Cloud summary consumes.
        if scenario == "C20c.client":
            cause = c20c_replay_cause(captures, started_ns, server_rows[scenario])
            verdict = "FAIL" if cause else "PASS"
            detail = f" cause={cause} root={scenario}/replay" if cause else ""
            print(
                f"SEAM_EVIDENCE e2e_all scenario={scenario} status={verdict} "
                f"seconds=0.000 evidence=replay:replays_real_death_protection_receipt{detail}"
            )
            failed |= cause is not None
            continue
        row = scenario.removesuffix(".client")
        module = f"e2e_{row.lower()}"
        matches = targets.get(row.lower(), [])
        package, test, names = matches[0] if len(matches) == 1 else (None, module, set())

        if scenario == "P12c.client":
            test = "e2e_p12c"
            results = server_rows.get(scenario, [])
            if len(results) != 1 or results[0] not in {
                ("e2e_all", "PASS"), ("e2e_all", "CAPTURED"), ("e2e_capture", "CAPTURED"),
            }:
                cause = "server-failed"
            else:
                cause = p12c_inline_replay(captures, started_ns, log)
        else:
            cause = replay_cause(row, package, test, names, captures, started_ns, server_rows.get(scenario), log)
        verdict = "FAIL" if cause else "PASS"
        detail = f" cause={cause} root={scenario}/replay" if cause else ""
        print(f"SEAM_EVIDENCE e2e_all scenario={scenario} status={verdict} "
              f"seconds=0.000 evidence=replay:{test}{detail}")
        failed |= cause is not None
        if row == "C20b" and "C20b.full" in selected:
            server_pass = server_rows.get("C20b.full") == [("e2e_all", "PASS")]
            full_cause = "server-failed" if not server_pass else cause
            full_verdict = "FAIL" if full_cause else "PASS"
            full_detail = f" cause={full_cause}" if full_cause else ""
            print(f"SEAM_EVIDENCE e2e_all scenario=C20b.full status={full_verdict} "
                  f"seconds=0.000 evidence=replay:{test}{full_detail}")
            failed |= full_cause is not None
    return int(failed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--validate", action="store_true")
    parser.add_argument("--started", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    sys.exit(main(args.log, os.environ.get("OTERYN_E2E_ROW_BATCH"), args.validate, args.started))
