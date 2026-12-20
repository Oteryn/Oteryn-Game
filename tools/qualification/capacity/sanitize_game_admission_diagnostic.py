"""Emit only recognized diagnostic fields from one authorized CI Game node."""
import re
import sys

EVENTS = {
    "fresh_admission_incomplete": {"phase", "ms"},
    "connection_admit_failed": {"end", "resource", "ms", "wait_ms"},
    "connection_admitted": {"ms"},
    "admission_refused": {"kind", "reason_code"},
    "admission_entry_decision": {"phase", "outcome", "elapsed_ms"},
    "join_read_refused": {"phase", "leaf", "outcome", "elapsed_ms"},
}
PHASES = {
    "input_gate", "foreground", "character", "staff_guard", "evidence",
    "publication", "composition", "verified_guards", "respawn_init",
    "respawn_spell_lane", "respawn_runtime_binding", "respawn_durable_epoch",
    "respawn_apply",
    "channel_guard", "reservation", "commit", "reconcile",
}
NUMBERS = {"ms", "wait_ms", "reason_code", "elapsed_ms"}
EVENT = re.compile(r'\bevent=([a-z_]+)(?=[\s,"\x27]|$)')
FIELD = re.compile(r'\b([a-z_]+)\s*(?:=|:)\s*["\x27]?([a-z0-9_]{1,48})(?=[\s,"\x27]|$)')


def safe_line(line):
    found = EVENT.search(line)
    if found is None or found[1] not in EVENTS:
        return None
    event = found[1]
    result = {}
    for key, value in FIELD.findall(line):
        if key not in EVENTS[event]:
            continue
        if key in NUMBERS:
            if re.fullmatch(r"[0-9]{1,9}", value):
                result[key] = value
        elif key == "phase" and event == "fresh_admission_incomplete":
            if value in PHASES:
                result[key] = value
        elif re.fullmatch(r"[a-z][a-z0-9_]{0,40}", value):
            result[key] = value
    return " ".join((event, *(f"{key}={value}" for key, value in result.items())))


if __name__ == "__main__":
    for raw in sys.stdin:
        safe = safe_line(raw)
        if safe is not None:
            print(safe)
