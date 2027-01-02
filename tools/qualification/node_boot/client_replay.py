#!/usr/bin/env python3
"""Gate selected node-boot rows on their registered fresh Rust replays."""

import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time

from matrix import (
    INLINE_REPLAYS, SCENARIO, TERMINAL, accepted_skip, group_rows, journey_groups,
)

ROOT = Path(__file__).resolve().parents[3]
# A replay that hangs, build included, ends its own row and not the shard.
REPLAY_SECONDS = 1500
PHASES = ROOT / "apps/game-server/src/qualification/client_phases"
# A selector body may open with line comments (for example a Premium requirement).
ROW = re.compile(
    r'e2e_row_selected\((\d+)\)\s*\{\s*(?://[^\n]*\s*)*'
    r'(?:verdict::indexed|character_prep::indexed_with_position_restore|(?:full|client)_row_\w+::run_packet)'
    r'\(\s*"([A-Za-z0-9]+\.(?:full|client))"'
)
SERVER_ROW = re.compile(
    r"^SEAM_EVIDENCE (e2e_all|e2e_capture) scenario=([A-Za-z0-9]+\.(?:full|client)) "
    r"status=(PASS|FAIL|SKIPPED|MISSING-SERVER|MISSING-CLIENT|CAPTURED)(?:\s|$)"
)
P04_CAPTURE_FILE = re.compile(r"^SEAM_EVIDENCE P04_CAPTURE_FILE name=(p04-[\w.-]+) sha256=([0-9a-f]{64})$")
# Every client crate, so that a replay is still found after it moves between them.
PACKAGES = (
    "apps/client", "crates/session", "tools/dev-client",
    *sorted(path.parent.relative_to(ROOT).as_posix()
            for path in ROOT.glob("crates/client-*/Cargo.toml")),
)
# A window crate is empty on Linux without this feature, its replays included.
WINDOW_GATE = '#![cfg(any(windows, feature = "bevy-shell"))]'
# The game server library holds the replays of its own observer rows. They run from
# the staged library test binary, or from cargo when the run built nothing ahead.
SERVER_PACKAGE = "oteryn-game-server"
SERVER_REPLAYS = "apps/game-server/src/qualification"
# A passing replay must also have printed this line. The S19 test returns early
# without a capture directory, and the marker shows that it did not.
REPLAY_MARKERS = {"e2e_s19_observer_typing_replay": r"^QUALIFICATION_REPLAY_HEAD=[0-9a-f]{40}$"}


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
    rows = {int(index): scenario for index, scenario in ROW.findall(source)}
    if len(rows) != len(re.findall(r"e2e_row_selected\(\d+\)", source)):
        raise RuntimeError("unmapped row selector")
    return {scenario for index, scenario in rows.items() if index in selected}, set(rows.values())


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


def unaccepted_skips(log):
    return sorted({
        match[1] for match in SCENARIO.finditer(log.read_text(errors="replace"))
        if match[2] == "SKIPPED" and not accepted_skip(match[1], match[4])
    })


def validate_rows(selected, registered, verdicts, skips):
    failed = 0
    for scenario in skips:
        failed = batch_failure("unaccepted-skip", scenario)
    for scenario in sorted(selected):
        count = len(verdicts.get(scenario, []))
        if count != 1:
            failed = batch_failure("missing-verdict" if count == 0 else "duplicate-verdict", scenario)
    # A rows-only run has no other journey groups supplying indexed verdicts.
    if os.environ.get("NODE_BOOT_E2E_ONLY", "").strip() == "rows":
        for scenario in sorted((verdicts.keys() & registered) - selected):
            failed = batch_failure("unexpected-verdict", scenario)
    return failed


def validate_groups(log, selection):
    """The journey groups of a World run: every row they declare, and no unexplained skip."""
    selected = ",".join(name.strip() for name in selection.split(",") if name.strip())
    item = {"entry": "node_boot", "world": True, "env": {"NODE_BOOT_E2E_ONLY": selected}}
    reported = {
        match[1] for match in SCENARIO.finditer(log.read_text(errors="replace"))
        if match[2] in TERMINAL
    }
    failed = 0
    for scenario in unaccepted_skips(log):
        failed = batch_failure("unaccepted-skip", scenario)
    for scenario in sorted(group_rows(item, journey_groups()) - reported):
        failed = batch_failure("missing-group-row", scenario)
    return failed


def capture_names(row, source):
    names = set(re.findall(rf'"({row}[-_.][\w.-]+\.(?:bin|txt|json))"', source))
    if row == "p04":
        names.discard("p04_shop_oracle.txt")
    return names


def replay_targets():
    """Map each client row to the replays that capture_replays.txt names for it.

    A row maps to one entry per named test, each with every definition found; a
    name defined more than once resolves to no single replay.
    """
    registry = ROOT / "tools/qualification/e2e_all/capture_replays.txt"
    named = {}
    for line in registry.read_text().splitlines():
        if line.strip() and not line.startswith("#"):
            row, test = line.split()
            named.setdefault(row, []).append(test)
    wanted = {test for tests in named.values() for test in tests}
    definitions = {}
    sources = [(f"oteryn-{Path(package).name}", f"{package}/src") for package in PACKAGES]
    for package, directory in [*sources, (SERVER_PACKAGE, SERVER_REPLAYS)]:
        for path in sorted((ROOT / directory).rglob("*.rs")):
            source = path.read_text()
            for test in set(re.findall(r"\bfn (\w+)\(", source)) & wanted:
                definitions.setdefault(test, []).append((package, source))
    return {
        row: [
            (test, [
                (package, capture_names(row.split(".", 1)[0].lower(), source))
                for package, source in definitions.get(test, [])
            ])
            for test in tests
        ]
        for row, tests in named.items()
    }


def c20c_binding_matches(captures, log):
    binding = (captures / "c20c-binding.txt").read_text()
    identity = r"session=[0-9a-f-]{36} command=[1-9][0-9]* sequence=[1-9][0-9]*"
    digest = lambda name: hashlib.sha256((captures / name).read_bytes()).hexdigest()
    frame = digest("c20c-command-result.bin")
    payload = digest("c20c-death-protection.bin")
    expected = digest("c20c-expected.txt")
    hashes = f"frame_sha256={frame} payload_sha256={payload} expected_sha256={expected}"
    if re.fullmatch(rf"{identity} {hashes}", binding) is None:
        return False
    proof = f"SEAM_EVIDENCE C20c_CHECK packet-and-fresh-admission PASS {binding}"
    return log.read_text(errors="replace").splitlines().count(proof) == 1


def p04_binding_matches(captures, names, log):
    claims = {}
    for line in log.read_text(errors="replace").splitlines():
        if match := P04_CAPTURE_FILE.fullmatch(line):
            name, digest = match.groups()
            if name in claims:
                return False
            claims[name] = digest
    return bool(names) and names == claims.keys() and all(
        hashlib.sha256((captures / name).read_bytes()).hexdigest() == digest
        for name, digest in claims.items()
    )


def c03_named_replay_matches(captures, log):
    prefix = "SEAM_EVIDENCE C03_NAMED_REPLAY passed=1 capture="
    proofs = [line.removeprefix(prefix) for line in log.read_text().splitlines()
              if line.startswith(prefix)]
    if len(proofs) != 1:
        return False
    directory, separator, replay_log = proofs[0].rpartition(" replay_log=")
    if not separator:
        return False
    root = captures.resolve()
    session = Path(directory).name
    if re.fullmatch(r"c03-[0-9a-f]{32}", session) is None or Path(directory) != root / session:
        return False
    capture = root / session
    report = capture.with_suffix(".replay.log")
    if capture.is_symlink() or not capture.is_dir() or Path(replay_log) != report:
        return False
    metadata = report.lstat()
    if not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1:
        return False
    lines = report.read_text().splitlines()
    return (
        lines.count(f"C03_LIVE_REPLAY {session}") == 1
        and lines.count("running 1 test") == 1
        and sum(line.startswith("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;")
                for line in lines) == 1
    )


def live_map_proved(row, log):
    """The row printed once that the live client's map showed every door change it made."""
    lines = log.read_text(errors="replace").splitlines()
    return lines.count(f"SEAM_EVIDENCE {row}_LIVE_MAP door-poses PASS") == 1


def dispatch_capture_failed(row, log):
    """A row's separate PostgreSQL dispatch capture (S16a, E01) reported a failure."""
    failed = f"SEAM_EVIDENCE {row.lower()}_dispatch_capture status=FAIL"
    return any(line == failed or line.startswith(failed + " ")
               for line in log.read_text(errors="replace").splitlines())


def print_tail(output, lines=40):
    """The end of a failed replay's output, marked so that no reader takes it for a verdict."""
    for line in output.splitlines()[-lines:]:
        print(f"  replay| {line}")


def package_features(package):
    """The cargo arguments without which the package's library holds no test."""
    for directory in PACKAGES:
        if f"oteryn-{Path(directory).name}" == package:
            gate = (ROOT / directory / "src/lib.rs").read_text().splitlines()
            return ["--features", "bevy-shell"] if WINDOW_GATE in gate else []
    return []


def replay_command(package, test):
    """The replay's command and working directory."""
    library = os.environ.get("NODE_BOOT_LIBTEST")
    if package == SERVER_PACKAGE and library:
        return [library, test, "--nocapture"], ROOT / "apps/game-server"
    return [os.environ.get("CARGO", "cargo"), "test", "--locked", "-p", package,
            *package_features(package), "--lib", test, "--", "--nocapture"], ROOT


def unreplayed_cause(scenario, server):
    """Why this row has nothing to replay, from the server's own single verdict."""
    if server is None or len(server) != 1:
        return None
    status = server[0][1]
    if status == "SKIPPED":
        return "SKIPPED", "server-skipped"
    if status.startswith("MISSING-"):
        return "FAIL", "server-" + status.lower()
    return None


def replay_cause(row, package, test, names, captures, server, log):
    # Some replays construct filenames from a prefix. Those replays check the
    # individual reads themselves, but still need at least one row-owned file.
    if captures is None or captures.is_symlink():
        return "capture-missing"
    if row == "C03":
        if server != [("e2e_all", "PASS")]:
            return "server-failed"
        try:
            if not c03_named_replay_matches(captures, log):
                return "capture-binding-mismatch"
        except (OSError, UnicodeError):
            return "capture-missing"
    else:
        files = set()
        for path in captures.glob(f"{row.lower()}[-_.]*"):
            metadata = path.lstat()
            if not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1:
                return "capture-missing"
            # An empty inventory and an empty quest log encode to zero bytes.
            if metadata.st_size or (row, path.name) in (
                    ("C20b", "c20b-inventory.bin"), ("W15d", "w15d-snapshot.bin")):
                files.add(path.name)
        required = names
        if row == "W05a":
            # The producer writes a countdown only when the server sent a notice.
            expected = captures / "w05a-expected.txt"
            try:
                if "countdown=absent" in expected.read_text().splitlines():
                    required = names - {"w05a-countdown.bin"}
            except (OSError, UnicodeError):
                return "capture-missing"
        if not files or not required <= files:
            return "capture-missing"
    if row == "P04" and package and server:
        if server != [("e2e_capture", "CAPTURED")]:
            return "server-failed"
        try:
            if not p04_binding_matches(captures, names, log):
                return "capture-binding-mismatch"
        except OSError:
            return "capture-missing"
    if row == "C20c":
        try:
            if not c20c_binding_matches(captures, log):
                return "capture-binding-mismatch"
        except (OSError, UnicodeError):
            return "capture-missing"
    if not package or not server:
        return "replay-not-run"

    try:
        command, directory = replay_command(package, test)
        started = time.monotonic()
        # timeout(1) ends the whole process group, the test binary under cargo included.
        result = subprocess.run(
            ["timeout", "--kill-after=10s", f"{REPLAY_SECONDS}s", *command], cwd=directory, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
    except OSError:
        return "replay-not-run"
    # Not `stage-*.log`: failure_summary.py reads those as server output.
    log.with_name(f"replay-{log.stem}-{row}-{test}.log").write_text(result.stdout)
    cause = replay_output_cause(test, result, time.monotonic() - started)
    if cause:
        print_tail(result.stdout)
        return cause
    if len(server) != 1 or server[0] not in {("e2e_all", "PASS"), ("e2e_capture", "CAPTURED")}:
        return "server-failed"
    return None


def replay_output_cause(test, result, seconds):
    # 137 is timeout's own SIGKILL only after the limit; earlier, something else killed the replay.
    if result.returncode == 124 or (result.returncode == 137 and seconds >= REPLAY_SECONDS):
        return "replay-timeout"
    if result.returncode == 137:
        return "replay-killed"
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
    marker = REPLAY_MARKERS.get(test)
    if marker and not re.search(marker, result.stdout, re.MULTILINE):
        return "replay-not-run"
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
        return validate_rows(selected, registered, server_rows, unaccepted_skips(log))

    targets = replay_targets()
    rows = sorted(
        scenario for scenario in selected
        if scenario.endswith(".client") or scenario in targets
    )
    if not rows:
        return 0
    capture_dir = os.environ.get("E2E_ALL_CAPTURE_DIR")
    captures = Path(capture_dir) if capture_dir else None
    failed = False
    for scenario in rows:
        row = scenario.split(".", 1)[0]
        server = server_rows.get(scenario)
        if inline := INLINE_REPLAYS.get(scenario):
            verdict = "PASS" if server == [("e2e_all", "PASS")] else "FAIL cause=server-failed"
            if verdict == "PASS" and inline == "live_map" and not live_map_proved(row, log):
                verdict = "FAIL cause=live-map-missing"
            print(f"SEAM_EVIDENCE e2e_all scenario={scenario} replay={inline} status={verdict}")
            failed |= verdict != "PASS"
            continue
        for test, found in targets.get(scenario) or [(f"e2e_{row.lower()}", [])]:
            package, names = found[0] if len(found) == 1 else (None, set())
            status, cause = unreplayed_cause(scenario, server) or (None, None)
            if status is None and dispatch_capture_failed(row, log):
                status, cause = "FAIL", "dispatch-capture-failed"
            if status is None:
                cause = replay_cause(row, package, test, names, captures, server, log)
                status = "FAIL" if cause else "PASS"
            detail = f" cause={cause}" if cause else ""
            print(f"SEAM_EVIDENCE e2e_all scenario={scenario} replay={test} status={status}{detail}")
            # --validate has already refused a skip without an accepted reason.
            failed |= status == "FAIL"
    return int(failed)


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[0] == "--validate-groups":
        sys.exit(validate_groups(Path(args[-1]), os.environ.get("NODE_BOOT_E2E_ONLY", "")))
    validate = args[0] == "--validate"
    sys.exit(main(Path(args[-1]), os.environ.get("OTERYN_E2E_ROW_BATCH"), validate))
