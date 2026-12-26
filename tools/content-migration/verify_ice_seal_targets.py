"""Check stable seal IDs against every indexed native B3 region (read-only)."""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region

TARGETS = ROOT / "content/quests/ice-islands-seals.json"


def declared_targets(document):
    declared = []
    for (x, y, floor), ordinal in document["seals"]:
        row = (x, y, floor, ordinal)
        if not all(type(value) is int for value in row):
            raise ValueError("invalid seal map identity")
        declared.append(row)
    # The original IDs follow coordinate order. Later IDs must be appended,
    # even if their positions would sort before the original targets.
    original = declared[:198]
    if len(original) != 198 or original != sorted(original):
        raise ValueError("stable seal ID order changed")
    return declared


def main() -> int:
    index_path = ROOT / "content/world/placements/index.json"
    payload = index_path.read_bytes()
    index = json.loads(payload)
    seal_palette = {
        number
        for number, entry in enumerate(index["palette"])
        if entry.get("source_item_id") == 7178
    }
    if not seal_palette or any(
        index["palette"][number].get("key") != "oteryn:item.tibia.i7178"
        or index["palette"][number].get("provisional") is not False
        for number in seal_palette
    ):
        raise SystemExit("seal palette is absent, provisional or incorrectly bound")
    actual: list[tuple[int, int, int, int]] = []
    for region in index["regions"]:
        data = (ROOT / region["path"]).read_bytes()
        if hashlib.sha256(data).hexdigest() != region["sha256"]:
            raise SystemExit(f"region digest mismatch: {region['path']}")
        floor, _, _, sectors = decode_region(data)
        for _, tiles in sectors:
            for x, y, _, _, _, items in tiles:
                ordinal = 0
                for palette, depth, _ in items:
                    if depth == 0:
                        if palette in seal_palette:
                            actual.append((x, y, -floor, ordinal))
                        ordinal += 1
    declared = declared_targets(json.loads(TARGETS.read_bytes()))
    if len(set(declared)) != len(declared) or len(set(actual)) != len(actual):
        raise SystemExit("duplicate seal map identity")
    if set(declared) != set(actual):
        raise SystemExit(
            f"seal identity mismatch: missing={len(set(actual) - set(declared))} "
            f"extra={len(set(declared) - set(actual))}"
        )
    print(
        f"seal targets: PASS {len(actual)} objects / {len(index['regions'])} regions; "
        f"placement-index sha256={hashlib.sha256(payload).hexdigest()}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
