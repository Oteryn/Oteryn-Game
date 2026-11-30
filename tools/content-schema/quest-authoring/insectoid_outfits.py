"""Materialize the western Hive tower claim against the captured B3 object."""
import argparse
import hashlib
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region  # noqa: E402

WORLD = ROOT / "content/world/placements"
REGION = WORLD / "region-z01-x130-y121.b3"
OUTPUT = ROOT / "content/quests/world-callbacks/insectoid-outfits.json"
SHARD = Path("content/quests/definitions/quests-00300-00351.json")
QUEST = "oteryn:quest.authored.insectoid_outfits_quest"
TRACK = "oteryn:quest-progress/hive/insectoid-claims"


def generate():
    raw = REGION.read_bytes()
    palette = json.loads((WORLD / "index.json").read_text())["palette"]
    z, _, _, sectors = decode_region(raw)
    (source,) = [
        (x, y, ordinal)
        for _, tiles in sectors
        for x, y, _, _, _, items in tiles
        if 33465 <= x <= 33495 and 31185 <= y <= 31210
        for ordinal, (index, _, attrs) in enumerate(item for item in items if item[1] == 0)
        if palette[index].get("source_item_id") == 13408 and not attrs
    ]
    x, y, ordinal = source
    (definition,) = [
        (index, record["definition"])
        for index, record in enumerate(json.loads((ROOT / SHARD).read_text())["records"])
        if record["definition"]["identity"]["key"] == QUEST
    ]
    index, record = definition
    digest = hashlib.sha256(
        json.dumps(record, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()
    ).hexdigest()
    canonical = f"canonical:{SHARD}:1#/records/{index}/definition:sha256:{digest}"
    region_hash = hashlib.sha256(raw).hexdigest()
    geometry = f"native:{REGION.relative_to(ROOT)}:sha256:{region_hash}"
    return {"schema": 1, "callbacks": [
        {
            "key": f"oteryn:quest-callback/hive-insectoid-claim-{stage}",
            "quest": QUEST,
            "trigger": "use",
            "selector": {
                "position": {"x": x, "y": y, "floor": -z},
                "ordinal": ordinal,
                "appearance": 13408,
            },
            "requires_world_admission": True,
            "reversible": False,
            "passages": [],
            "offerings": [],
            "return_on_failure": False,
            "failure_message": "The Hive requires an active scent and more War Experience.",
            "requires_premium": True,
            "storage": [{"track": TRACK, "minimum": stage, "maximum": stage, "set": stage + 1}],
            "track_initials": {TRACK: 0},
            "completes": stage == 2,
            "effects": {"outfit_reward": {"outfit": "oteryn:outfit.insectoid", "addons": stage}},
            "achievements": ["oteryn:achievement/bane_of_the_hive"] if stage == 2 else [],
            "sources": [
                canonical,
                "tibiawiki-br:45931@401315; cumulative War Experience, western tower remains and rewards",
                geometry,
            ],
        }
        for stage in range(3)
    ]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    text = json.dumps(generate(), indent=2) + "\n"
    if parser.parse_args().check:
        if OUTPUT.read_text() != text:
            sys.exit(f"Regenerate {OUTPUT.relative_to(ROOT)} with {Path(__file__).name}")
    else:
        OUTPUT.write_text(text)
