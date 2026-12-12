"""Lower Rotem Valos's Cartography 101 survey to NPC and carried-map callbacks.

Ported from the unmerged q115 branch (8a826f4641) and rebased onto the
existing direct survey-tool route (Dangerous Depths charting): the player uses
the carried Adventurer's Map without a target while standing inside the
landmark's survey area. Use spots are the TibiaWiki Cartography 101
Quest/Spoiler (revid 926495) mapper coordinates; rows marked ``approach`` name
an entrance or a guide area because the spoiler gives no exact use spot.
"""

import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region  # noqa: E402

QUEST = "oteryn:quest.authored.cartography_101_quest"
NPC = "oteryn:npc.rotem_valos"
MAP = "oteryn:item.tibia.i22107"
ACHIEVEMENT = "oteryn:achievement/cartography_101"
TRACK = "oteryn:quest-progress/chosen/cartography-101/"
ASSIGNMENT = TRACK + "assignment"
COUNT = TRACK + "surveyed"
EN = "https://tibia.fandom.com/index.php?curid=75152&oldid=926495"
EN_BASE = "https://tibia.fandom.com/index.php?curid=75150&oldid=847006"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/rotem_valos.lua:58-61"

# name: (x, y, z, half_width, half_height, basis). The survey area is the
# inclusive rectangle around the reference tile on its floor.
SITES = {
    "asura-palace": (32953, 32685, 7, 7, 7, "spoiler use spot"),
    "blood-shrine": (32999, 31611, 11, 7, 7, "spoiler use spot"),
    "chakoya-iceberg": (32624, 32586, 7, 7, 7, "approach: iceberg, igloo room absent from the imported map"),
    "corym-black-market": (32290, 32812, 11, 7, 7, "spoiler use spot"),
    "desert-scarab-lair": (33321, 32637, 12, 7, 7, "spoiler use spot"),
    "dragon-caves": (33072, 32656, 6, 7, 7, "spoiler use spot"),
    "dryad-gardens": (33226, 32012, 9, 7, 7, "spoiler use spot"),
    "forbidden-sanctuary": (33315, 32675, 9, 31, 31, "approach: temple floor -2 anywhere"),
    "grimvale": (33338, 31679, 7, 21, 15, "approach: Grimvale island footprint"),
    "hive-outpost": (32163, 32838, 7, 10, 10, "approach: outpost ramp, surface"),
    "medusa-tower": (32865, 32830, 7, 7, 7, "spoiler use spot"),
    "mountain-scarab-lair": (33078, 32532, 10, 7, 7, "spoiler use spot"),
    "old-fortress": (33223, 31648, 7, 7, 7, "spoiler use spot"),
    "quara-grotto": (32208, 32887, 8, 10, 10, "approach: grotto ramp, floor -1"),
    "swamp-of-lost-souls": (32729, 31895, 8, 7, 7, "spoiler use spot"),
    "tiquanda-spider-caves": (32880, 32909, 9, 7, 7, "spoiler use spot"),
    "treeling-witch": (33321, 31950, 8, 7, 7, "spoiler use spot"),
    "water-elemental-caverns": (32679, 32964, 8, 7, 7, "spoiler use spot"),
}


def storage(track, low, high, set_to, **options):
    return {"track": track, "minimum": low, "maximum": high, "set": set_to, **options}


def track(key, maximum):
    return {"key": key, "quest": QUEST, "initial": 0, "min": 0, "max": maximum,
            "writable": True, "sources": [EN]}


def landmark(x, y, z, half_w, half_h, palette, walkable, cache):
    """The non-house walkable Ground nearest the reference tile, inside the area."""
    name = f"region-z{z:02d}-x{x // 256:03d}-y{y // 256:03d}.b3"
    if name not in cache:
        path = ROOT / "content/world/placements" / name
        cache[name] = decode_region(path.read_bytes())[3] if path.exists() else []
    candidates = [
        (max(abs(tx - x), abs(ty - y)), abs(tx - x) + abs(ty - y), tx, ty)
        for _, tiles in cache[name]
        for tx, ty, _, house, _, items in tiles
        if not house and items and items[0][2] is None
        and abs(tx - x) <= half_w and abs(ty - y) <= half_h
        and not palette[items[0][0]]["provisional"]
        and palette[items[0][0]]["source_item_id"] in walkable
    ]
    if not candidates:
        raise SystemExit(f"no walkable Ground inside the survey area at {x},{y},{z}")
    _, _, tx, ty = min(candidates)
    return {"x": tx, "y": ty, "floor": -z}


def build():
    palette = json.loads((ROOT / "content/world/placements/index.json").read_text())["palette"]
    walkable = {
        int(record["identity"]["key"].removeprefix("oteryn:terrain.tibia.i"))
        for path in (ROOT / "content/world/terrain").glob("terrain-*.json")
        for record in json.loads(path.read_text())["records"]
        if record["walkable"].get("value") is True
        and record["identity"]["key"].startswith("oteryn:terrain.tibia.i")
    }
    total = len(SITES)
    cache = {}
    world = []
    for name, (x, y, z, half_w, half_h, basis) in SITES.items():
        anchor = landmark(x, y, z, half_w, half_h, palette, walkable, cache)
        world.append({
            "key": "oteryn:quest-callback/authored-cartography-101-" + name,
            "quest": QUEST,
            "trigger": "use",
            "selector": {"position": anchor, "ordinal": 0, "unique": None,
                         "action": None, "appearance": None},
            "lever": None,
            "reversible": False,
            "requires_world_admission": True,
            "passages": [],
            "teleport": None,
            "storage": [
                storage(ASSIGNMENT, 1, 1, 1, preserve=True),
                storage(TRACK + name, 0, 0, 1),
                storage(COUNT, 0, total - 1, 1, increment=True),
            ],
            "offerings": [],
            "item_on_target": {"item": MAP, "count": 1, "replacement": None,
                               "target_replacement": None, "reusable": True,
                               "selected_instance": True},
            "return_on_failure": False,
            "failure_message": None,
            "success_message": "You have charted this location on your map.",
            "achievements": [ACHIEVEMENT],
            "sources": [EN, CRYSTAL, f"oteryn-authored:cartography-101:{basis}:{x},{y},{z}"],
            "effects": {
                "direct_use_area": [
                    {"x": x - half_w, "y": y - half_h, "floor": -z},
                    {"x": x + half_w, "y": y + half_h, "floor": -z},
                ],
                "magic": {"effect": 10},
                # TibiaWiki: the achievement comes with the last charted spot.
                "achievement_at": {"track": COUNT, "minimum": total, "maximum": total},
            },
        })

    def callback(name, keys, guards, reply, topic=0, next_topic=0, **terms):
        return {"key": "oteryn:quest-reward/cartography-101/" + name,
                "quest": QUEST, "npc": NPC, "keywords": keys, "topic": topic,
                "next_topic": next_topic, "storage": guards, "take": [], "give": None,
                "outfit": None, "achievement": None, "reply": reply,
                "sources": [EN, CRYSTAL], **terms}

    gift = {"item": MAP, "count": 1, "contents": []}
    # Transcript: TibiaWiki Cartography 101 Quest/Spoiler (revid 926495) and
    # s2ward/tibia 8824eb3 data/npcs/text/Thais/Adventurers'_Guild/Rotem_Valos.txt.
    npc = [
        callback("assign", ["map"], [storage(ASSIGNMENT, 0, 0, 1)], [
            "Alright, here is a map of Tibia including some areas we have marked only vaguely. It can be folded and shows various locations above and below sea level. ...",
            "I will also give you a list of interesting spots and landmarks we have not covered. If you venture there in your travels - please try to draw them on your map as good as you can. The more adventurers to help us, the more detailed our maps will become!",
        ], give=gift, requires_premium=True),
        callback("report", ["map"], [storage(ASSIGNMENT, 1, 1, 2),
                                     storage(COUNT, total, total, total, preserve=True)], [
            "Looks like you found all the locations! A lot of the things we heard were true it seems - does that tell us something about rumours or not? You even marked some of the harder to reach landmarks - good job!",
        ], completes=True,
            failure_reply=["How is it going? Did you find anything worth charting? Make sure to show us the results once you have visited all the locations from our list."]),
    ]
    tracks = [track(ASSIGNMENT, 2), track(COUNT, total)]
    return {
        "npc-callbacks": {"schema": 1, "tracks": tracks, "callbacks": npc},
        "world-callbacks": {"schema": 1, "callbacks": world},
    }


if __name__ == "__main__":
    for family, data in build().items():
        path = ROOT / "content/quests" / family / "cartography-101.json"
        raw = json.dumps(data, indent=2) + "\n"
        if "--check" in sys.argv:
            if path.read_text() != raw:
                raise SystemExit(f"stale Cartography 101 content {path}")
        else:
            path.write_text(raw)
