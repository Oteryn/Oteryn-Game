"""Lower Rotem's survey and report, resolving the pinned approaches against B3."""

import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region

QUEST = "oteryn:quest.authored.cartography_101_quest"
NPC = "oteryn:npc.rotem_valos"
MAP = "oteryn:item.tibia.i22107"
TRACK = "oteryn:quest-progress/cartography-101/"
ASSIGNMENT = TRACK + "assignment"
COUNT = TRACK + "surveyed"
BR = "https://www.tibiawiki.com.br/index.php?curid=36271&oldid=431843"
EN = "https://tibia.fandom.com/index.php?curid=75152&oldid=926495"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/rotem_valos.lua:58-61"
CANARY = "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/npc/rotem_valos.lua:116"

# Use the documented survey coordinate where present. The other rows use
# the BR guide's nearest coordinate for the same landmark (its approach).
SITES = {
    "asura-palace": (32950, 32695, 7),
    "blood-shrine": (33111, 31726, 7),
    "chakoya-iceberg": (32635, 32566, 9),
    "corym-black-market": (32267, 32815, 11),
    "desert-scarab-lair": (33235, 32577, 7),
    "dragon-caves": (33070, 32656, 6),
    "dryad-gardens": (33264, 32013, 7),
    "forbidden-sanctuary": (33316, 32673, 7),
    "grimvale": (33305, 31719, 7),
    "hive-outpost": (32165, 32834, 7),
    "medusa-tower": (32852, 32814, 7),
    "mountain-scarab-lair": (33080, 32547, 7),
    "old-fortress": (33219, 31661, 7),
    "quara-grotto": (32206, 32883, 7),
    "swamp-of-lost-souls": (32709, 31939, 7),
    "tiquanda-spider-caves": (32851, 32870, 7),
    "treeling-witch": (33322, 31946, 8),
    "water-elemental-caverns": (32678, 32964, 7),
}
REACH = 2
EXACT = {"chakoya-iceberg", "corym-black-market", "dragon-caves", "treeling-witch"}


def storage(track, low, high, set_to, **options):
    return {"track": track, "minimum": low, "maximum": high, "set": set_to, **options}


def track(key, maximum):
    return {"key": key, "quest": QUEST, "initial": 0, "min": 0, "max": maximum,
            "writable": True, "sources": [BR, EN]}


def native_landmark(x, y, z, palette, walkable):
    directory = ROOT / "content/world/placements"
    name = f"region-z{z:02d}-x{x // 256:03d}-y{y // 256:03d}.b3"
    _, _, _, sectors = decode_region((directory / name).read_bytes())
    candidates = (
        (max(abs(tx - x), abs(ty - y)), abs(tx - x) + abs(ty - y), tx, ty,
         palette[items[0][0]]["source_item_id"])
        for _, tiles in sectors
        for tx, ty, _, house, _, items in tiles
        if not house and items and items[0][2] is None
        and not palette[items[0][0]]["provisional"]
        and palette[items[0][0]]["source_item_id"] in walkable
    )
    _, _, tx, ty, appearance = min(candidates)
    return {"position": {"x": tx, "y": ty, "floor": -z}, "appearance": appearance, "ordinal": 0}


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
    ice_entry = next(
        row["selector"]["native"]
        for row in json.loads((ROOT / "content/quests/shared-access-callbacks.json").read_text())["callbacks"]
        if row["key"] == "oteryn:quest-callback/m01b/chakoya-iceberg-mini-world-change/s1/entry"
    )
    world = []
    for name, coordinates in SITES.items():
        # The retained Iceberg entry gives a playable anchor for the documented
        # igloo, whose source-floor tile is missing from the imported map.
        anchor = ice_entry if name == "chakoya-iceberg" else native_landmark(*coordinates, palette, walkable)
        at = anchor["position"]
        x, y, z = coordinates
        source_kind = "survey" if name in EXACT else "approach"
        world.append({
            "key": "oteryn:quest-callback/cartography-101/" + name,
            "quest": QUEST, "trigger": "use",
            "selector": {**anchor, "native": anchor},
            "lever": None, "reversible": False, "passages": [], "teleport": None,
            "storage": [
                storage(ASSIGNMENT, 1, 1, 1, preserve=True),
                storage(TRACK + name, 0, 0, 1),
                storage(COUNT, 0, total - 1, 1, increment=True),
            ],
            "track_initials": {TRACK + name: 0},
            "offerings": [], "return_on_failure": False,
            "failure_message": "This landmark has already been charted or the survey is inactive.",
            "success_message": "You chart this landmark on your map. Check your quest journal for progress.",
            "requires_world_admission": True,
            "item_on_target": {"item": MAP, "count": 1, "replacement": None,
                               "target_replacement": None, "reusable": True,
                               "selected_instance": True},
            "sources": [BR, EN, CRYSTAL, CANARY, f"BR {source_kind} anchor: {x},{y},{z}"],
            # A carried map USE charts the landmark from any tile within two of its anchor.
            "effects": {"direct_use_area": [
                {**at, "x": at["x"] - REACH, "y": at["y"] - REACH},
                {**at, "x": at["x"] + REACH, "y": at["y"] + REACH},
            ]},
        })
        if name == "hive-outpost":
            world[-1]["required_completed_quests"] = [
                "oteryn:quest.authored.hive_outpost_mini_world_change"
            ]
            world[-1]["sources"].append("https://tibia.fandom.com/index.php?curid=76240&oldid=969491")
            world[-1]["failure_message"] = (
                "Complete the Hive Outpost survey and use your assigned map on an uncharted landmark."
            )

    def callback(name, keys, guards, reply, **terms):
        return {"key": "oteryn:quest-reward/cartography-101/" + name,
                "quest": QUEST, "npc": NPC, "keywords": keys, "topic": 0,
                "next_topic": 0, "storage": guards, "take": [], "give": None,
                "outfit": None, "achievement": None, "reply": [reply],
                "sources": [BR, EN, CRYSTAL, CANARY], **terms}

    gift = {"item": MAP, "count": 1, "contents": []}
    npc = [
        callback("assign", ["map"], [storage(ASSIGNMENT, 0, 0, 1)],
                 "Take this map. Use it near each of the eighteen landmarks listed in your journal, then bring it back to me.",
                 give=gift, requires_premium=True),
        callback("replace", ["lost"], [storage(ASSIGNMENT, 1, 1, 1, preserve=True)],
                 "Here is a replacement map. The entries you charted are still in your journal.",
                 give=gift, counter={"track": TRACK + "replacements", "maximum": 10000},
                 inventory=[{"item": MAP, "minimum": 0, "maximum": 0}]),
        callback("report", ["map", "report"], [storage(ASSIGNMENT, 1, 1, 2),
                                               storage(COUNT, total, total, total, preserve=True)],
                 "You charted all eighteen landmarks. Thank you for completing the guild survey.",
                 present=[{"item": MAP, "count": 1}], completes=True,
                 achievement="oteryn:achievement/cartography_101",
                 failure_reply=["Bring your map back when the survey is complete."]),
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
