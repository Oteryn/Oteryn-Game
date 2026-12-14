"""Attach verified walking facts to NPCs added after the presence import."""

import hashlib
import json
from pathlib import Path


# Crystal 201189f8 data-global/npc/<key>.lua:10-11 supplies the cadence and
# radius for the source repairs (Ra'Clette is raclette.lua). Their flags
# specify floorchange=false. Ellipses keeps its existing admitted movement
# fields. The engine default speed is 55 (S10-AUDIT.md).
MOVEMENT = {
    "atui": (2000, 2),
    "brom": (2000, 2),
    "brutus": (2000, 2),
    "ellipses": (1500, 2),
    "eustacios_spy_rat": (2000, 1),
    "gunther": (2000, 2),
    "harlow": (2000, 2),
    "ra_clette": (2000, 2),
    "roughington": (2000, 2),
    "shadowpunch": (2000, 2),
    "sniff": (2000, 2),
    "victor": (2000, 2),
}


def install(repo_root: Path, package: Path) -> None:
    path = package / "definitions/declarations.json"
    document = json.loads(path.read_bytes())
    actors = {
        row["identity"]["key"]: row
        for row in document["records"]
        if row["kind"] == "NPC"
    }
    behaviors = {
        row["target"]["key"]: row["data"]["profile"]["movement"]
        for row in document["authoring_profiles"]
        if row["data"]["kind"] == "Behavior"
    }
    terrain = repo_root / "content/npcs/s10-walk-heights.json"
    values = {
        "base_speed": {"type": "Integer", "value": 55},
        "floor_change": {"type": "Boolean", "value": False},
        "walk_height_sha256": {
            "type": "Text",
            "value": hashlib.sha256(terrain.read_bytes()).hexdigest(),
        },
    }
    changed = False
    for stem, (interval, radius) in MOVEMENT.items():
        key = f"oteryn:npc.{stem}"
        actor = actors[key]
        movement = behaviors[actor["behavior"]["key"]]
        if not movement["can_walk"] or movement["wander"] != {
            "interval_ms": interval,
            "radius_tiles": radius,
        }:
            raise ValueError(f"Walking source changed for {key}")
        fields = actor["fields"]
        for suffix, value in values.items():
            field_path = f"oteryn:source.npc.{suffix}"
            matching = [field for field in fields if field["field_path"] == field_path]
            expected = {"field_path": field_path, "value": value}
            if not matching:
                fields.append(expected)
                changed = True
            elif matching != [expected]:
                raise ValueError(f"Conflicting {field_path} on {key}")
        fields.sort(key=lambda field: field["field_path"])
    if changed:
        path.write_text(
            json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n",
            encoding="utf-8",
        )
