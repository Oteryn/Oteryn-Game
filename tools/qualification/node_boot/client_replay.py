#!/usr/bin/env python3
"""Gate node boot's selected client rows on their fresh Rust replays."""

import argparse
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[3]
PHASES = ROOT / "apps/game-server/src/qualification/client_phases"
SCENARIO = r"[A-Za-z0-9_.-]+\.(?:full|client)"
ROW_SELECTOR = re.compile(r"\be2e_row_selected\s*\(\s*(\d+)\s*\)")
ROW_REPORTER = re.compile(
    rf'\s*\{{\s*(?://[^\n]*\n\s*)*(?:verdict::indexed\s*\(\s*"({SCENARIO})"\s*,'
    r'|(\w+::\w+)\s*\(\s*clients\s*[,\)])'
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
    rf"^SEAM_EVIDENCE (e2e_all|e2e_capture) scenario=({SCENARIO}) "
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
    rows = {}
    for selector in ROW_SELECTOR.finditer(source):
        index = int(selector[1])
        match = ROW_REPORTER.match(source, selector.end())
        if match is None:
            raise RuntimeError(f"unmapped row selector {index}")
        scenario, reporter = match.groups()
        if reporter is not None:
            scenario = LEGACY_REPORTERS.get(reporter)
            if scenario is None:
                raise RuntimeError(f"unmapped row selector {index}: {reporter}")
        if index in rows:
            raise RuntimeError(f"duplicate row selector {index}")
        rows[index] = scenario
    return {scenario for index, scenario in rows.items() if index in selected}, set(rows.values())


def read_verdicts(log):
    verdicts = {}
    for line in log.read_text(errors="replace").splitlines():
        if match := SERVER_ROW.match(line):
            kind, scenario, status = match.groups()
            if kind == "e2e_capture" and (not scenario.endswith(".client") or status != "CAPTURED"):
                continue
            if status == "CAPTURED" and not scenario.endswith(".client"):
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
                row = scenario.rsplit(".", 1)[0].lower()
                targets.setdefault(row, []).append(
                    (f"oteryn-{Path(package).name}", test, capture_names(row, source))
                )
    targets["p11"] = [(
        "oteryn-game-server",
        registered["P11.client"],
        {"p11-frames.bin", "p11-commands.bin", "p11-provenance.json",
         "p11-envelopes.json", "p11-malformed-frames.bin"},
    )]
    return targets


def replay_cause(row, package, test, names, captures, started_ns, server, log, *, full=False):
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

    command = [os.environ.get("CARGO", "cargo"), "test", "--locked", "-p", package]
    env = os.environ.copy()
    if row == "P11":
        outcomes = {("e2e_all", "PASS")} if full else {
            ("e2e_all", "PASS"), ("e2e_all", "CAPTURED"), ("e2e_capture", "CAPTURED"),
        }
        if len(server) != 1 or server[0] not in outcomes:
            return "server-failed"
        anchors = re.findall(r"^SEAM_EVIDENCE P11_CAPTURE provenance=(.+)$",
                             log.read_text(errors="replace"), re.MULTILINE)
        if len(anchors) != 1:
            return "capture-missing"
        env["OTERYN_P11_LIVE_PROVENANCE"] = anchors[0]
        command.extend(["--features", "qualification-clock,qualification-unprivileged"])
    test_filter = [test, "--", "--nocapture"]
    if row == "P11":
        test_filter = [
            f"qualification::client_world::client_row_p11::{test}",
            "--", "--nocapture", "--ignored", "--exact",
        ]
    try:
        result = subprocess.run(
            [*command, "--lib", *test_filter],
            cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
    except OSError:
        return "replay-not-run"
    log.with_name(f"{log.stem}-{row}.replay.log").write_text(result.stdout)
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

    rows = sorted(
        scenario for scenario in selected
        if scenario.endswith(".client") or scenario == "P11.full"
    )
    if not rows:
        return 0
    capture_dir = os.environ.get("E2E_ALL_CAPTURE_DIR")
    started_ns = started.stat().st_mtime_ns if started and capture_dir else None
    captures = Path(capture_dir or ".")
    targets = replay_targets()
    failed = False
    for scenario in rows:
        row = scenario.rsplit(".", 1)[0]
        module = f"e2e_{row.lower()}"
        matches = targets.get(row.lower(), [])
        package, test, names = matches[0] if len(matches) == 1 else (None, module, set())
        cause = replay_cause(
            row, package, test, names, captures, started_ns, server_rows.get(scenario), log,
            full=scenario == "P11.full",
        )
        verdict = "FAIL" if cause else "PASS"
        detail = f" cause={cause} root={scenario}/replay" if cause else ""
        print(f"SEAM_EVIDENCE e2e_all scenario={scenario} status={verdict} "
              f"seconds=0.000 evidence=replay:{test}{detail}")
        failed |= cause is not None
    return int(failed)


def p11_batch(batch):
    selected, _ = selected_rows(batch)
    targets = {"P11.full": "54:1", "P11.client": "166:1"}
    p11 = selected & targets.keys()
    if p11:
        if len(selected) != 1:
            raise ValueError("P11 replay requires a single selected row")
        return targets[p11.pop()]
    return ""


if __name__ == "__main__":
    batch = os.environ.get("OTERYN_E2E_ROW_BATCH")
    if sys.argv[1:] == ["--p11-batch"]:
        try:
            print(p11_batch(batch))
        except (ValueError, RuntimeError) as error:
            print(f"NODE_BOOT_P11_BATCH=FAIL reason={error}", file=sys.stderr)
            sys.exit(1)
        sys.exit(0)
    parser = argparse.ArgumentParser()
    parser.add_argument("--validate", action="store_true")
    parser.add_argument("--started", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    sys.exit(main(args.log, batch, args.validate, args.started))
