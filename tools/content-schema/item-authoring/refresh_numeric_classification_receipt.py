"""Reissue numeric17 for the optional classification capabilities field."""

import json
import subprocess
import sys
from pathlib import Path

import refresh_spkg2_qualification_receipts as receipts


def main():
    module = "lower_numeric_modifier17_packet"
    source = "docs/agents/evidence/OTV2-20261002-item-numeric-modifier17-current-receipt-v11.json"
    expected = "343f46372aeb78085c9a35fd2d84ef8595a75ac422ac203d8e2878034e04d966"
    raw = (receipts.ROOT / source).read_bytes()
    if receipts.digest(raw) != expected:
        raise ValueError("numeric17 predecessor receipt changed")
    packet = json.loads(raw)
    path = "crates/gameplay/content/src/content/reference_playable.rs"
    current = (receipts.ROOT / path).read_bytes()
    field = b"    pub capabilities: ReferenceItemField<[ReferenceItemField<bool>; 24]>"
    annotated = b"    #[serde(default)]\n" + field
    if current.count(annotated) != 1 or (
        receipts.digest(current.replace(annotated, field)) != packet["input_pins"][path]
    ):
        raise ValueError("expected only the classification capabilities default")
    packet["input_pins"][path] = receipts.digest(current)
    receipts.write_successor(
        receipts.ROOT,
        (module, "RECEIPT", source, expected, 12),
        packet,
        raw,
        "1375b0d04d1fbb3464a527a744bb2fd999eeca23",
        "Item classification capabilities now default to Unknown when absent",
        receipts.HERE + Path(__file__).name,
    )
    subprocess.run(
        [sys.executable, receipts.HERE + module + ".py"], cwd=receipts.ROOT, check=True
    )


if __name__ == "__main__":
    main()
