#!/usr/bin/env python3
"""Gate node boot's selected client rows on their fresh Rust replays."""

import hashlib
import json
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
            if kind == "e2e_capture" and not (
                scenario.endswith(".client") and status == "CAPTURED"
                or scenario == "I07.full" and status == "CAPTURED"
            ):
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
    targets["e2e_i07"] = [(
        "oteryn-client", "e2e_i07_real_replies_replay_through_play_outbox",
        {"i07-expected.txt", "i07-restore.json", "i07-restore-request.bin",
         "i07-relog-character.bin"}
        | {f"i07-{phase}-{side}.wire" for phase in ("loot", "relog", "readback")
           for side in ("server", "client")}
        | {f"i07-{key}{suffix}" for key in range(1, 21) for suffix in (".json", "-request.bin")},
    )]
    return targets


def read_i07_live_session(log, captures):
    marker = "I07_FULL_LIVE_CAPTURE" if captures.name == "i07-full" else "I07_LIVE_CAPTURE"
    uuid = r"[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}"
    sessions = re.findall(
        rf"^SEAM_EVIDENCE {marker} session=({uuid}) relog=({uuid}) final=({uuid})$",
        log.read_text(), re.MULTILINE,
    )
    if len(sessions) != 1 or len(set(sessions[0])) != 3:
        return None
    first, relog, final = sessions[0]
    fields = {"command_id", "game_session_id", "payload", "server_sequence", "status"}

    def read_fields(pairs):
        values = dict(pairs)
        if len(pairs) != len(fields) or values.keys() != fields:
            raise ValueError("invalid I07 envelope keys")
        return values

    try:
        for key in [*range(1, 21), 24, 26, 27, 28, 29, 30, 31, *(range(21, 24) if captures.name == "i07-full" else ())]:
            envelope = json.loads((captures / f"i07-{key}.json").read_text(),
                                  object_pairs_hook=read_fields)
            if not isinstance(envelope, dict) or envelope["game_session_id"] != (first if key < 12 else relog):
                return None
        restore = json.loads((captures / "i07-restore.json").read_text(), object_pairs_hook=read_fields)
        if not isinstance(restore, dict) or restore["game_session_id"] != final:
            return None
    except (OSError, ValueError):
        return None
    return f"{first} relog={relog} final={final}"


def i07_capture_integrity(log, captures, files):
    entries = re.findall(
        r"^SEAM_EVIDENCE I07_CAPTURE_DIGEST file=(i07-[a-z0-9.-]+) sha256=([0-9a-f]{64})$",
        log.read_text(), re.MULTILINE,
    )
    digests = dict(entries)
    return len(entries) == len(digests) and digests.keys() == files and all(
        not (captures / name).is_symlink()
        and hashlib.sha256((captures / name).read_bytes()).hexdigest() == digest
        for name, digest in digests.items()
    )


def replay_cause(row, package, test, names, captures, server, log):
    # Some replays construct filenames from a prefix. Those replays check the
    # individual reads themselves, but still need at least one row-owned file.
    files = {path.name for path in captures.glob(f"{row.lower()}[-_.]*")
             if path.is_file() and path.stat().st_size}
    if not files or not names <= files:
        return "capture-missing"
    if not package or not server:
        return "replay-not-run"

    try:
        cargo_options = []
        test_options = ["--nocapture"]
        if row.lower() == "i07":
            root = captures.parent if captures.name == "i07-full" else captures
            marker = root / ".stage-start"
            if not marker.is_file():
                return "capture-stale"
            started = marker.stat().st_mtime_ns
            if any((captures / name).stat().st_mtime_ns <= started for name in files):
                return "capture-stale"
            i07_session = read_i07_live_session(log, captures)
            if i07_session is None:
                return "replay-failed"
            if not i07_capture_integrity(log, captures, files):
                return "capture-integrity"
            cargo_options.extend(("--features", "bevy-shell"))
            test_options.extend(("--ignored", "--exact"))
        opts = {"env": {**os.environ, "E2E_ALL_CAPTURE_DIR": str(captures)}} if captures.name == "i07-full" else {}
        test_filter = f"play::tests::feature_0098_quick_loot::{test}" if row.lower() == "i07" else test
        result = subprocess.run(
            [os.environ.get("CARGO", "cargo"), "test", "--locked", "-p", package,
             *cargo_options, "--lib", test_filter, "--", *test_options],
            cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **opts,
        )
    except OSError:
        return "replay-not-run"
    replay_log = captures / "i07-native-replay.log" if row.lower() == "i07" else log.with_name(
        f"{log.stem}-{row}.replay.log"
    )
    replay_log.write_text(result.stdout)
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
    if row.lower() == "i07":
        if not i07_capture_integrity(log, captures, files):
            return "capture-integrity"
        replay = re.findall(r"^I07_NATIVE_REPLAY session=([^\s]+ relog=[^\s]+ final=[^\s]+)$",
                            result.stdout, re.MULTILINE)
        if replay != [i07_session]:
            return "replay-failed"
    if len(server) != 1 or server[0] not in {("e2e_all", "PASS"), ("e2e_capture", "CAPTURED")}:
        return "server-failed"
    return None


def main(log, batch, validate=False, *, mode=None):
    try:
        selected, registered = selected_rows(batch)
    except ValueError:
        return batch_failure("malformed-batch")
    if not selected:
        return batch_failure("empty-batch")
    server_rows = read_verdicts(log)
    if validate:
        return validate_rows(selected, registered, server_rows)

    rows = sorted(scenario for scenario in selected if scenario.endswith(".client") or scenario == "I07.full")
    if mode == "--i07-only":
        rows = [row for row in rows if row in {"I07.client", "I07.full"}]
    elif mode == "--exclude-i07":
        excluded = [row for row in rows if row in {"I07.client", "I07.full"}]
        if excluded:
            for scenario in excluded:
                print(f"SEAM_EVIDENCE e2e_all scenario={scenario} "
                      "replay=e2e_i07_real_replies_replay_through_play_outbox "
                      "status=FAIL cause=i07-excluded")
            return 1
    if not rows:
        return 0
    captures = Path(os.environ.get("E2E_ALL_CAPTURE_DIR") or "/dev/null")
    targets = replay_targets()
    failed = False
    for scenario in rows:
        row = scenario.removesuffix(".client").removesuffix(".full")
        module = f"e2e_{row.lower()}"
        matches = targets.get(module, [])
        package, test, names = matches[0] if len(matches) == 1 else (None, module, set())
        scenario_captures = captures / "i07-full" if scenario == "I07.full" else captures
        cause = replay_cause(row, package, test, names, scenario_captures, server_rows.get(scenario), log)
        verdict = f"FAIL cause={cause}" if cause else "PASS"
        print(f"SEAM_EVIDENCE e2e_all scenario={scenario} replay={test} status={verdict}")
        failed |= cause is not None
    return int(failed)


if __name__ == "__main__":
    args = sys.argv[1:]
    mode = args[0] if len(args) > 1 else None
    if mode == "--require-i07-world" or args == ["--require-i07-world"]:
        try:
            selected, _ = selected_rows(os.environ.get("OTERYN_E2E_ROW_BATCH"))
        except ValueError:
            sys.exit(0)  # Batch validation owns malformed selectors.
        sys.exit(int(bool({"I07.client", "I07.full"} & selected)))
    sys.exit(main(Path(args[-1]), os.environ.get("OTERYN_E2E_ROW_BATCH"), mode == "--validate", mode=mode))
