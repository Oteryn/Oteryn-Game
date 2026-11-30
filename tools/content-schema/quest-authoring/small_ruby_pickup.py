"""Lower the retained Mintwallin fire-field pickup to an authored collection."""

import hashlib
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "world-authoring"))
from world_region_codec import decode_region


def main():
    root = Path(__file__).resolve().parents[3]
    definitions = Path("content/quests/definitions/quests-00300-00351.json")
    region = Path("content/world/placements/region-z15-x126-y125.b3")
    quest = "oteryn:quest.authored.small_ruby_quest"
    track = "oteryn:quest-progress/authored/small-ruby/pickup"
    recipe = next(
        row["definition"]["recipe"]
        for row in json.loads((root / definitions).read_bytes())["records"]
        if row["definition"]["identity"]["key"] == quest
    )
    recipe_hash = hashlib.sha256(
        json.dumps(recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()

    x, y = 32437, 32174
    depth, _, _, sectors = decode_region((root / region).read_bytes())
    palette = json.loads((root / region.parent / "index.json").read_bytes())["palette"]
    tile = next(tile for _, tiles in sectors for tile in tiles if tile[:2] == (x, y))
    items = [(palette[index]["source_item_id"], layer, attrs) for index, layer, attrs in tile[-1]]
    if depth != 15 or tile[3] or items != [(103, 0, None), (3030, 0, {"count": 1}), (2123, 0, None)]:
        raise ValueError("Mintwallin fire-field ruby placement differs from source")
    placement = x << 32 | y << 16 | depth << 8 | 1
    sources = [
        f"{definitions}:{quest}",
        f"{region}#({x},{y},-{depth})/1",
        *(ref["url"] for ref in recipe["source_refs"]),
    ]
    binding = {
        "schema": 1,
        "quests": [{
            "quest": quest,
            "recipe_sha256": recipe_hash,
            "sources": sources,
            "tracks": [{"key": track, "initial": 0, "minimum": 0, "maximum": 1}],
            "stages": [{
                "key": "s3",
                "completes": True,
                "trigger": {
                    "kind": "collect",
                    "collection": {
                        "key": "oteryn:quest-collection/authored-small-ruby-pickup",
                        "items": [{
                            "item": "oteryn:item.tibia.i3030",
                            "count": 1,
                            "map_source": placement,
                        }],
                        "storage": [{"track": track, "minimum": 0, "maximum": 0, "set": 1}],
                        "sources": sources,
                    },
                },
            }],
        }],
    }
    output = root / "content/quests/authored-bindings/small_ruby_quest.json"
    output.write_text(json.dumps(binding, indent=2) + "\n")


if __name__ == "__main__":
    main()
