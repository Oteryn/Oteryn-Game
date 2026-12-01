"""Project the retained WVAR camps and bind the authored once-per-character route."""
import argparse
import hashlib
import json
import re
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
AUTHORING = Path(__file__).parent
sys.path.insert(0, str(ROOT / "tools/content-schema/quest-authoring"))
from qengine_access import callback, position

QUEST = "authored.nomads_mini_world_change"
TRACK = "oteryn:quest-progress/nomads_mini/stage"
# Ground and chest action identify placed objects only within their exact tile.
MARKER = 65495
GROUND = 231
CHEST = 2472
BASE_SPAWN_GROUPS = {
    "oteryn:spawn.x33123_y32661_z7",
    "oteryn:spawn.x33145_y32661_z7",
    "oteryn:spawn.x33204_y32616_z7",
    "oteryn:spawn.x33208_y32592_z7",
}
# Existing northeastern chest, retained Shadow Tomb cache offset and a southern
# offset adjacent to the retained Ancient Ruins spawn group.
ROUTE = (
    ("northeast_ancient_ruins_tomb", "ham", 33202, 32614, 3582, 10),
    ("northeast_shadow_tomb", "fish", 33220, 32580, 3578, 50),
    ("south_ancient_ruins_tomb", "fur-bag", 33141, 32658, 7343, 1),
)


def replaced_spawns():
    groups = {}
    for path in sorted((ROOT / "content/world/spawns").glob("spawns-*.json")):
        for record in json.loads(path.read_bytes())["records"]:
            group = record["declaration"]
            key = group["identity"]["key"]
            if key in BASE_SPAWN_GROUPS:
                groups[key] = group["points"]
    if groups.keys() != BASE_SPAWN_GROUPS:
        raise ValueError("missing base Nomad camp spawn source")
    return [
        dict(position=[point["cell"][axis] for axis in ("x", "y", "floor")],
             creature=point["creature"], respawn_ms=point["respawn_ms"])
        for key in sorted(groups) for point in groups[key]
    ]


def generate():
    source = json.loads((AUTHORING / "nomads-camp-source.json").read_bytes())
    del source["key"], source["chance_permille"]
    source["assumption"] += (
        " The Q115 route marks the retained northeastern chest and authors two "
        "supply cache offsets. The three rewards use the selected Oteryn recipe."
    )
    source["replaced_spawns"] = replaced_spawns()
    definition_path = "content/quests/definitions/quests-00300-00351.json"
    raw = (ROOT / definition_path).read_bytes()
    recipe, = [
        r["definition"]["recipe"] for r in json.loads(raw)["records"]
        if r["definition"]["identity"]["key"] == "oteryn:quest." + QUEST
    ]
    if not recipe["requirements"]["premium"] or recipe["repeat"]["kind"] != "once":
        raise ValueError("Nomads eligibility drift")
    if [(r["name"], r["count"]) for r in recipe["reward_intents"]] != [
        ("Ham", 10), ("Fish", 50), ("Fur Bag", 1), ("Small Emerald", 3),
        ("Black Pearl", 1), ("Small Topaz", 1), ("Silver Amulet", 1), ("Chest Robber", 1),
    ] or len(recipe["stages"]) != 6:
        raise ValueError("Nomads reward or route drift")
    variants = {v["key"]: v for v in source["variants"]}
    inactive = {tuple(tile["position"]): tile for tile in source["inactive_tiles"]}
    rows = []
    for i, (camp, name, x, y, reward, count) in enumerate(ROUTE):
        variant = variants[camp]
        for use in (False, True):
            at = (x, y if use else y - 1, 7)
            inactive.setdefault(at, dict(position=at, flags=None, entries=[[GROUND, None, None]]))
            active = {tuple(tile["position"]): tile for tile in variant["tiles"]}
            tile = active.setdefault(at, dict(position=at, flags=None, entries=[[GROUND, None, None]]))
            if use:
                tile["entries"] = [entry for entry in tile["entries"] if entry[0] != CHEST]
                tile["entries"].append([CHEST, MARKER, None])
            else:
                if tile["entries"][0][0] != GROUND:
                    raise ValueError(f"Nomads trail ground drift at {at}")
                tile["entries"][0] = [GROUND, MARKER, None]
            variant["tiles"] = list(active.values())
            row = callback(
                f"authored-nomads-{name}-{'cache' if use else 'explore'}",
                QUEST, "use" if use else "step_in", source["source"],
                at=position(*at), appearance=CHEST if use else GROUND, action=MARKER,
            )
            before = 2*i - 1 + int(use)
            row["storage"] = [dict(track=TRACK, minimum=before, maximum=before, set=before+1)]
            row["track_initials"] = {TRACK: -1}
            row["premium_required"] = True
            row["world_change"] = f"nomads/{camp}"
            region = f"content/world/placements/region-z07-x{x//256:03}-y{y//256:03}.b3"
            region_sha = hashlib.sha256((ROOT / region).read_bytes()).hexdigest()
            row["sources"] = [
                f"oteryn-authored:nomads/{camp}; {source['source']}",
                f"canonical:{definition_path}:sha256:{hashlib.sha256(raw).hexdigest()}",
                f"oteryn:source-map:{region}:sha256:{region_sha}",
            ]
            if use:
                row["item_reward"] = dict(item=f"oteryn:item.tibia.i{reward}", count=count, contents=[])
                if i == 2:
                    row["item_reward"]["backpack_outputs"] = [
                        dict(item=intent["item"]["key"], count=intent["count"])
                        for intent in recipe["reward_intents"][3:7]
                    ]
                    row["achievements"] = ["oteryn:achievement/chest_robber"]
                    row["completes"] = True
            rows.append(row)
    source["inactive_tiles"] = list(inactive.values())
    for variant in source["variants"]:
        del variant["tags"]
    return source, rows


def validate_placements(document):
    def positions(rows):
        places = {tuple(row["position"]) for row in rows}
        return (1 <= len(rows) <= 256 and len(places) == len(rows)
                and all(0 <= x <= 65535 and 0 <= y <= 65535 and 0 <= z <= 15
                        for x, y, z in places))

    tile_sets = [document["inactive_tiles"], *(v["tiles"] for v in document["variants"])]
    spawn_sets = [document["replaced_spawns"], *(v["spawns"] for v in document["variants"])]
    if (not all(positions(rows) and all(1 <= len(row["entries"]) <= 64 for row in rows)
                for rows in tile_sets)
            or not all(positions(rows) and all(
                row["creature"].startswith("oteryn:creature.")
                and 17 <= len(row["creature"].encode()) <= 512
                and 1000 <= row["respawn_ms"] <= 86400000 for row in rows) for rows in spawn_sets)):
        raise ValueError("invalid Nomad camp placements")


def layer_text(document):
    # Keep related placement coordinates and stack facts on the same line.
    rendered = json.dumps(document, indent=2)
    return re.sub(r'(?m)^( +)\{\n\1  "position":.*?^\1\}(?=,?$)',
                  lambda m: m[1] + json.dumps(json.loads(m[0])), rendered, flags=re.S) + "\n"


def write(path, text, check):
    if check:
        if path.read_text() != text:
            raise ValueError(f"stale Nomads content: {path.relative_to(ROOT)}")
    else:
        path.write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    document, rows = generate()
    validate_placements(document)
    write(ROOT / "content/encounters/world-changes/nomads-camps.json", layer_text(document), args.check)
    path = ROOT / "content/quests/authored-world-callbacks.json"
    callbacks = json.loads(path.read_text())
    callbacks["callbacks"] = [
        row for row in callbacks["callbacks"]
        if not row["key"].startswith("oteryn:quest-callback/authored-nomads-")
    ] + rows
    callbacks["callbacks"].sort(key=lambda row: row["key"])
    write(path, json.dumps(callbacks, ensure_ascii=False, indent=2) + "\n", args.check)
