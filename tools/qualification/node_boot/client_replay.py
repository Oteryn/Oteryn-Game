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
    r'e2e_row_selected\((\d+)\)\s*\{\s*(?://[^\n]*\n\s*)*(?:verdict::indexed\("([A-Za-z0-9-]+\.(?:full|client))"'
    r'|(\w+::\w+)\(clients(?:,[^)\n]*)?\))'
)
# These older indexed call sites invoke their reporters directly.
LEGACY_REPORTERS = {
    "full_e2ef19::run_packet": "S04b.full",
    "full_e2ef18::run_packet": "C14.full",
    "full_e2ef20::run_packet": "E02.full",
    "full_e2ef20::greet_ten": "NPC-GREET-10.full",
    "client_row_c07::run_client_packet": "C07.client",
}
SERVER_ROW = re.compile(
    r"^SEAM_EVIDENCE (e2e_all|e2e_capture) scenario=([A-Za-z0-9-]+\.(?:full|client)) "
    r"status=(PASS|FAIL|SKIPPED|MISSING-SERVER|MISSING-CLIENT|CAPTURED)(?:\s|$)"
)
M01_REPLAY = "e2e_m01::replays_live_m01_receipts"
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
    return {scenario for index, scenario in rows.items() if index in selected}, set(rows.values())


def requires_replay(scenario):
    return scenario == "M01.full" or scenario.endswith(".client")


def m01_capture_matches(log, scenario, captures, names):
    records = re.findall(
        rf"^SEAM_EVIDENCE M01_CAPTURE_FILE scenario={re.escape(scenario)} "
        r"name=([a-z0-9-]+) sha256=([0-9a-f]{64})$",
        log.read_text(errors="replace"), re.MULTILINE,
    )
    expected = dict(records)
    return len(records) == len(expected) and expected.keys() == names and all(
        hashlib.sha256((captures / name).read_bytes()).hexdigest() == digest
        for name, digest in expected.items()
    )


def read_verdicts(log):
    verdicts = {}
    for line in log.read_text(errors="replace").splitlines():
        if match := SERVER_ROW.match(line):
            kind, scenario, status = match.groups()
            if kind == "e2e_capture" and (not requires_replay(scenario) or status != "CAPTURED"):
                continue
            if status == "CAPTURED" and not requires_replay(scenario):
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
            tests = set(re.findall(r"#\[test\]\s*fn (\w+)\(", source))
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


def replay_cause(row, package, test, names, captures, started_ns, server, log, scenario=None):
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
    if scenario is not None:
        if files != names or not m01_capture_matches(log, scenario, captures, names):
            return "capture-digest-mismatch"
        if server != [("e2e_capture", "CAPTURED")]:
            return "server-failed"
    if not package or not server:
        return "replay-not-run"

    try:
        command = [os.environ.get("CARGO", "cargo"), "test", "--locked", "-p", package,
                   "--lib", test, "--", "--nocapture"]
        if test == M01_REPLAY:
            command.extend(("--ignored", "--exact"))
        replay_env = None if scenario is None else dict(os.environ, M01_REPLAY_SCENARIO=scenario)
        result = subprocess.run(
            command, cwd=ROOT, env=replay_env, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True,
        )
    except OSError:
        return "replay-not-run"
    log.with_name(f"{log.stem}-{row}.replay.log").write_text(result.stdout)
    if test == M01_REPLAY:
        for line in result.stdout.splitlines():
            if line.startswith((f"test {test} ...", "test result:")):
                print(line, flush=True)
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
    qualified_test = re.escape(test)
    if test != M01_REPLAY:
        qualified_test = rf"(?:\w+::)*{qualified_test}"
    passed_test = re.search(rf"^test {qualified_test} \.\.\. ok$", result.stdout, re.MULTILINE)
    if counts != [("1", "0")] or not passed_test:
        return "replay-failed"
    if scenario is not None and not m01_capture_matches(log, scenario, captures, names):
        return "capture-digest-mismatch"
    if len(server) != 1 or server[0] not in {
        ("e2e_all", "PASS"), ("e2e_all", "CAPTURED"), ("e2e_capture", "CAPTURED"),
    }:
        return "server-failed"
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

    rows = sorted(scenario for scenario in selected if requires_replay(scenario))
    if not rows:
        return 0
    capture_dir = os.environ.get("E2E_ALL_CAPTURE_DIR")
    started_ns = started.stat().st_mtime_ns if started and capture_dir else None
    captures = Path(capture_dir or ".")
    targets = replay_targets()
    failed = False
    for scenario in rows:
        row = scenario.split(".", 1)[0]
        module = f"e2e_{row.lower()}"
        m01 = scenario in {"M01.client", "M01.full"}
        if m01:
            row = "m01" if scenario == "M01.client" else "m01full"
            names = {f"{row}-{name}" for name in (
                "run", "complete", "capabilities", "land-1", "land-2", "land-3", "land-4",
                "autowalk", "return-walk", "interrupt-walk", "stop",
                "turn-east", "turn-south", "turn-west", "turn-north", "follow", "stop-follow",
            )}
            matches = [("oteryn-dev-client", M01_REPLAY, names)]
        else:
            matches = targets.get(row.lower(), [])
        package, test, names = matches[0] if len(matches) == 1 else (None, module, set())
        cause = replay_cause(
            row, package, test, names, captures, started_ns, server_rows.get(scenario), log,
            scenario if m01 else None,
        )
        verdict = "FAIL" if cause else "PASS"
        detail = f" cause={cause} root={scenario}/replay" if cause else ""
        print(f"SEAM_EVIDENCE e2e_all scenario={scenario} status={verdict} "
              f"seconds=0.000 evidence=replay:{test}{detail}")
        failed |= cause is not None
    return int(failed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--validate", action="store_true")
    parser.add_argument("--started", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    sys.exit(main(args.log, os.environ.get("OTERYN_E2E_ROW_BATCH"), args.validate, args.started))
