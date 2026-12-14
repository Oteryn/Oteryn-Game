"""Every catalogue House stands on its engine House in the committed base map (HOUSE-1).

The runtime maps a House key to its engine House id (`provenance.engine_house.house_id`)
and checks doors, tiles and entry against the House ids of the map tiles. A record whose
client layout sits on another engine House would hand its owner the wrong building.
"""

from __future__ import annotations

import json
import sys
from collections import Counter
from functools import cache
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
sys.path.insert(0, str(HERE.parent / "world-authoring"))

import world_region_codec as codec


@cache
def map_houses() -> dict[tuple[int, int, int], int]:
    """(x, y, z) -> engine House id of every House tile in content/world/placements."""
    houses = {}
    for path in sorted((REPO / "content" / "world" / "placements").glob("*.b3")):
        z, _, _, sectors = codec.decode_region(path.read_bytes())
        for _, tiles in sectors:
            for x, y, _, house, _, _ in tiles:
                if house:
                    houses[(x, y, z)] = house
    return houses


def catalogue() -> list[dict]:
    records = []
    for path in sorted((REPO / "content" / "houses").glob("houses-*.json")):
        records += json.loads(path.read_text(encoding="utf-8"))["houses"]
    return records


def test_every_record_stands_on_its_engine_house():
    houses = map_houses()
    records = catalogue()
    assert len(records) == len({h["provenance"]["source_id"] for h in records})
    crossed = []
    for record in records:
        engine = record["provenance"]["engine_house"]["house_id"]
        ids = Counter(
            houses.get(tuple(position))
            for position in record["tiles"] + record["doors"]
        )
        ids.pop(None, None)
        majority = ids.most_common(1)[0][0] if ids else None
        if majority != engine:
            crossed.append((record["name"], engine, majority))
    assert crossed == []
