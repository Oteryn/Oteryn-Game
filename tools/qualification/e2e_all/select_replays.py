"""Select real capture replays using evidence from this invocation of node_boot."""
from pathlib import Path
import re
import sys


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "node_boot"))
from row_selection import selected_rows


NODE_BOOT_REPLAY = "e2e_m06_replays_current_node_key_door"


def capture_writers(log):
    return set(re.findall(
        r"(?m)^SEAM_EVIDENCE (?:e2e_all|e2e_capture) scenario=(\S+) "
        r"status=(?:PASS|CAPTURED)(?: |$)",
        log.read_text(),
    ))


def registrations():
    registered = {}
    for line in Path(__file__).with_name("capture_replays.txt").read_text().splitlines():
        if line and not line.startswith("#"):
            writer, name = line.split()
            registered[name] = writer
    return registered


def expected_writers(registered):
    return set(selected_rows()) & set(registered.values())


def select(log, captures, ignored, listing):
    registered = registrations()
    writers = capture_writers(log)
    missing = expected_writers(registered) - writers
    if missing:
        raise SystemExit("\n".join(f"{row}: missing success verdict" for row in sorted(missing)))
    excluded = set(ignored.read_text().splitlines())
    for line in listing.read_text().splitlines():
        if not line.endswith(": test") or line in excluded:
            continue
        name = line.removesuffix(": test")
        test = name.rsplit("::", 1)[-1]
        if test == NODE_BOOT_REPLAY:
            continue  # The shared gate holds this row's private run and compiler provenance.
        writer = registered.get(test)
        if writer is None or writer in writers:
            yield name
        elif writer.startswith("file:") and (captures / writer[5:]).is_file():
            yield name


def verify_passes(logs):
    registered = registrations()
    expected = expected_writers(registered) - {"M06.client"}
    passed = {
        registered.get(name.rsplit("::", 1)[-1])
        for log in logs if log.is_file()
        for name in re.findall(r"(?m)^test (\S+) \.\.\. ok$", log.read_text())
    }
    if missing := expected - passed:
        raise SystemExit("\n".join(f"{row}: no passing capture replay" for row in sorted(missing)))


def verify_m06_node(log):
    verdict = re.compile(
        rf"^SEAM_EVIDENCE e2e_all scenario=M06\.client status=PASS "
        rf"seconds=0\.000 evidence=replay:{NODE_BOOT_REPLAY}$", re.MULTILINE,
    )
    if len(verdict.findall(log.read_text())) != 1:
        raise SystemExit("M06.client: missing or duplicate shared replay verdict")


def verify_m06(log):
    """Require both routed PostgreSQL cases, including their client assertions."""
    lines = log.read_text().splitlines()
    for case, test in (
        ("m06_desert_level_door", "m06_desert_level_door_opens_after_earned_level_and_relog"),
        ("m06_mining_helmet_door", "m06_mining_helmet_door_opens_after_budrik_acceptance_and_relog"),
    ):
        if lines.count(f"POSTGRES_CASE_COMPLETED {case} client_replays=4") != 1:
            raise SystemExit(f"M06.client: missing or duplicate live replay evidence for {test}")


if __name__ == "__main__":
    if sys.argv[1] == "--m06-selected":
        print(int("M06.client" in selected_rows()))
    elif sys.argv[1] == "--verify-m06-node":
        verify_m06_node(Path(sys.argv[2]))
    elif sys.argv[1] == "--verify-m06":
        verify_m06(Path(sys.argv[2]))
    elif sys.argv[1] == "--verify-passes":
        verify_passes(map(Path, sys.argv[2:]))
    else:
        for test in select(*map(Path, sys.argv[1:])):
            print(test)
