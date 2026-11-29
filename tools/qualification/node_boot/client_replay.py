#!/usr/bin/env python3
"""Gate the cloud wrapper's selected client rows on their fresh Rust replays."""

import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[3]
PHASES = ROOT / "apps/game-server/src/qualification/client_phases"
SCENARIO = r"[A-Za-z0-9_.-]+\.(?:full|client)"
ROW_SELECTOR = re.compile(r"\be2e_row_selected\s*\(\s*(\d+)\s*\)")
ROW_REPORTER = re.compile(
    rf'\s*\{{\s*(?:verdict::indexed\s*\(\s*"({SCENARIO})"\s*,'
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
    scenarios = {scenario for index, scenario in rows.items() if index in selected}
    if "P04.full" in scenarios:
        scenarios.add("P04.client")
    return scenarios, set(rows.values())


def read_verdicts(log):
    verdicts = {}
    for line in log.read_text(errors="replace").splitlines():
        if match := SERVER_ROW.match(line):
            kind, scenario, status = match.groups()
            if kind == "e2e_capture" and (not scenario.endswith(".client") or status != "CAPTURED"):
                continue
            if kind == "e2e_all" and status == "CAPTURED":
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


P04_TEST = "e2e_p04_replays_query_and_refused_start_weekly"
UUID7 = r"[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}"
P04_FRAME = r"[1-9][0-9]*"
P04_BOUNDARY = rf"{UUID7},{UUID7}(?:,{P04_FRAME}){{6}}"
P04_BINDING = re.compile(
    r"^SEAM_EVIDENCE e2e_capture scenario=P04[.]client status=CAPTURED evidence="
    rf"(?P<binding>below={P04_BOUNDARY};at={P04_BOUNDARY};availability={UUID7},{P04_FRAME},{P04_FRAME},{P04_FRAME};carried={UUID7},{P04_FRAME},{P04_FRAME};mixed={UUID7},{P04_FRAME},{P04_FRAME},{P04_FRAME};relock={P04_FRAME},{P04_FRAME};locked={P04_FRAME},{P04_FRAME});",
    re.MULTILINE,
)


def replay_targets():
    targets = {}
    for package in PACKAGES:
        for path in (ROOT / package / "src").rglob("e2e_*.rs"):
            module = path.stem
            source = path.read_text()
            if "E2E_ALL_CAPTURE_DIR" not in source:
                continue
            tests = re.findall(r"#\[test\]\s*fn (\w+)\(", source)
            if len(tests) != 1:
                tests = [test for test in tests if test.startswith(f"{module}_")]
            names = capture_names(module.removeprefix("e2e_"), source)
            targets.setdefault(module, []).extend(
                (f"oteryn-{Path(package).name}", test, names) for test in tests
            )
    # The mail replay lives alongside the existing panel tests in play.rs.
    mail = ROOT / "apps/client/src/features/0115-mail/tests/play.rs"
    targets["e2e_e09"] = [(
        "oteryn-client", "e2e_e09_real_mail_outcomes_replay_into_mail_panel",
        capture_names("e09", mail.read_text()),
    )]
    targets["e2e_p04"] = [(
        "oteryn-client-ui", P04_TEST,
        {"p04-query.json", "p04-refused.json", "p04-readmission.json", "p04-expected.txt",
         "p04-master-query.json", "p04-master-start.json", "p04-master-readmission.json",
         "p04-master-availability.json", "p04-master-carried.json", "p04-master-depot-inbox.json", "p04-master-locked.json", "p04-master-mixed.json", "p04-master-relog-locked.json", "p04-master-assignments.json"},
    )]
    return targets


P04_FILE = re.compile(r"^SEAM_EVIDENCE P04_CAPTURE_FILE name=([a-z0-9.-]+) sha256=([a-f0-9]{64})$", re.MULTILINE)


def matching_p04_capture(captures, names, evidence):
    if len(evidence) != len(names) or {name for name, _ in evidence} != names:
        return False
    try:
        return all(
            not (captures / name).is_symlink()
            and hashlib.sha256((captures / name).read_bytes()).hexdigest() == digest
            for name, digest in evidence
        )
    except OSError:
        return False


def replay_cause(row, package, test, names, captures, server, log):
    # Some replays construct filenames from a prefix. Those replays check the
    # individual reads themselves, but still need at least one row-owned file.
    files = {path.name for path in captures.glob(f"{row.lower()}[-_.]*")
             if path.is_file() and path.stat().st_size}
    if not files or not names <= files:
        return "capture-missing"
    if not package or not server:
        return "replay-not-run"

    cargo = os.environ.get("CARGO", "cargo")
    cargo_filter = test
    test_args = ["--nocapture"]
    replay_env = None
    if row == "P04":
        if server != [("e2e_capture", "CAPTURED")]:
            return "server-failed"
        live_log = log.read_text(errors="replace")
        bindings = P04_BINDING.findall(live_log)
        capture_evidence = P04_FILE.findall(live_log)
        if not matching_p04_capture(captures, names, capture_evidence):
            return "capture-missing"
        if len(bindings) != 1:
            return "capture-missing"
        cargo_filter = f"task_board::e2e_p04::{test}"
        test_args += ["--ignored", "--exact"]
        if cargo != "cargo":
            return "replay-not-run"
        toolchain = Path("/workspace/oteryn-env/rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin")
        cargo = str(toolchain / "cargo")
        replay_env = {**os.environ, "E2E_P04_BINDING": bindings[0],
                      "RUSTC": str(toolchain / "rustc")}
        replay_env.pop("RUSTC_WRAPPER", None)
        replay_env.pop("RUSTC_WORKSPACE_WRAPPER", None)

    try:
        result = subprocess.run(
            [cargo, "test", "--locked", "-p", package,
             "--lib", cargo_filter, "--", *test_args],
            cwd=ROOT, env=replay_env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
    except OSError:
        return "replay-not-run"
    log.with_name(f"{log.stem}-{row}.replay.log").write_text(result.stdout)
    if row == "P04" and not matching_p04_capture(captures, names, capture_evidence):
        return "capture-missing"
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
    if len(server) != 1 or server[0] not in {("e2e_all", "PASS"), ("e2e_capture", "CAPTURED")}:
        return "server-failed"
    return None


def main(log, batch, validate=False):
    try:
        selected, registered = selected_rows(batch)
    except ValueError:
        return batch_failure("malformed-batch")
    if not selected:
        return batch_failure("empty-batch")
    server_rows = read_verdicts(log)
    if validate:
        return validate_rows(selected, registered, server_rows)

    rows = sorted(scenario for scenario in selected if scenario.endswith(".client"))
    if not rows:
        return 0
    captures = Path(os.environ["E2E_ALL_CAPTURE_DIR"])
    targets = replay_targets()
    failed = False
    for scenario in rows:
        row = scenario.removesuffix(".client")
        module = f"e2e_{row.lower()}"
        matches = targets.get(module, [])
        package, test, names = matches[0] if len(matches) == 1 else (None, module, set())
        cause = replay_cause(row, package, test, names, captures, server_rows.get(scenario), log)
        verdict = f"FAIL cause={cause}" if cause else "PASS"
        print(f"SEAM_EVIDENCE e2e_all scenario={scenario} replay={test} status={verdict}")
        failed |= cause is not None
    return int(failed)


if __name__ == "__main__":
    args = sys.argv[1:]
    if args == ["--contains-p04"]:
        try:
            selected, _ = selected_rows(os.environ.get("OTERYN_E2E_ROW_BATCH"))
        except ValueError:
            sys.exit(1)
        sys.exit("P04.client" not in selected)
    validate = args[0] == "--validate"
    sys.exit(main(Path(args[-1]), os.environ.get("OTERYN_E2E_ROW_BATCH"), validate))
