"""Emit only recognized diagnostic fields from the dedicated Game test node."""
import re
import sys

EVENTS = ("admission_refused", "admission_entry_decision", "join_read_refused",
          "promotion_login_snapshot_unavailable", "join_snapshot_refused",
          "connection_admit_failed", "connection_admitted", "join_progress", "transport_close")
TOKEN_FIELDS = {"kind", "phase", "outcome", "leaf", "end", "resource", "entry_stage", "served", "cause"}
NUM_FIELDS = {"reason_code", "attempts", "elapsed_ms", "held_ms", "ms", "wait_ms"}
FIELD = re.compile(r'\b([a-z_]+)\s*(?:=|:)\s*["\']?([a-zA-Z0-9_]{1,48})(?=[\s,"\'\]]|$)')


def safe_line(line):
    event = next((name for name in EVENTS if re.search(rf'\bevent={name}\b', line)), None)
    if event is None:
        return None
    fields = []
    for key, value in FIELD.findall(line):
        if (key in TOKEN_FIELDS and re.fullmatch(r"[a-z][a-z0-9_]{0,40}", value)) or (
            key in NUM_FIELDS and re.fullmatch(r"[0-9]{1,9}", value)
        ):
            fields.append(f"{key}={value}")
    return " ".join((event, *fields))


if __name__ == "__main__":
    emitted = 0
    for raw in sys.stdin:
        safe = safe_line(raw)
        if safe is not None:
            print(safe)
            emitted += 1
            if emitted >= 4096:
                break
