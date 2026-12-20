"""Emit only recognized diagnostic fields from the dedicated Game test node."""
import re
import sys

EVENTS = ("admission_refused", "admission_entry_decision", "join_read_refused",
          "promotion_login_snapshot_unavailable", "join_snapshot_refused")
TOKEN_FIELDS = {"kind", "phase", "outcome", "leaf"}
NUM_FIELDS = {"reason_code", "attempts", "elapsed_ms", "held_ms"}
FIELD = re.compile(r'\b([a-z_]+)\s*(?:=|:)\s*["\']?([a-zA-Z0-9_]{1,48})(?=[\s,"\'\]]|$)')


def safe_line(line):
    event = next((name for name in EVENTS if re.search(rf'\b{name}\b', line)), None)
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
    for raw in sys.stdin:
        safe = safe_line(raw)
        if safe is not None:
            print(safe)
