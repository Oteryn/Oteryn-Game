#!/usr/bin/env python3
"""Assert ordering, timings and the readiness budget on a real node log."""
import re
import sys
from pathlib import Path


EXPECTED_STAGES = (
    "configuration",
    "bundle",
    "database",
    "reset_recovery",
    "content_activation",
    "maps",
    "items",
    "monsters",
    "bind",
)
# The node repeats its completed stages once, right before it publishes readiness
# (`boot_report::log_completed_stages`; its `spawns` line is not an expected stage).
RECAP_STAGES = (
    "configuration",
    "bundle",
    "database",
    "content_activation",
    "maps",
    "bind",
)


def boot_publishes_readiness_after_all_stages_with_durations(log: Path, wait_seconds: int) -> None:
    stages = []
    content_activated = None
    for line in log.read_text().splitlines():
        event = re.match(r"oteryn-game-server ts=(\d+) .*? module=node event=(\w+)(?: |$)", line)
        if event is None:
            continue
        timestamp, name = event.groups()
        if name == "content_activated":
            content_activated = int(timestamp)
        elif name == "boot_stage":
            duration = re.search(r' stage=(?:"([^"]+)"|(\w+)) ms=(\d+)$', line)
            if duration is None:
                raise AssertionError(f"malformed boot_stage: {line}")
            stage = duration[1] or duration[2]
            if stage in EXPECTED_STAGES:
                stages.append(stage)
        elif name == "readiness" and 'detail="ready=true ownership_generation=' in line:
            expected = EXPECTED_STAGES + RECAP_STAGES
            if tuple(stages) != expected:
                raise AssertionError(f"readiness after {stages}, expected {list(expected)}")
            if content_activated is None or not 0 <= int(timestamp) - content_activated <= wait_seconds * 1000:
                raise AssertionError(f"readiness exceeded {wait_seconds} seconds after content activation")
            return
    raise AssertionError("node did not publish readiness")


if __name__ == "__main__":
    name = boot_publishes_readiness_after_all_stages_with_durations.__name__
    try:
        boot_publishes_readiness_after_all_stages_with_durations(Path(sys.argv[1]), int(sys.argv[2]))
    except (AssertionError, OSError) as error:
        sys.exit(f"{name} FAIL {error}")
    print(f"{name} PASS")
