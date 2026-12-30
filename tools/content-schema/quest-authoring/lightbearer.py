#!/usr/bin/env python3
"""Generate the Lightbearer callbacks from BR 450104 and retained World placements."""
import hashlib
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region

QUEST = "oteryn:quest.authored.the_lightbearer"
TRACK = "oteryn:quest-progress/lightbearer/mission"
DEED = "oteryn:quest-progress/lightbearer/deed"
PREFIX = "oteryn:quest-callback/lightbearer/"
DEFINITIONS = "content/quests/definitions/quests-00300-00351.json"
WIKI = "https://www.tibiawiki.com.br/index.php?title=The_Lightbearer&oldid=450104"

FANDOM = "https://tibia.fandom.com/wiki/"
DEED_TEXT = (
    "Deed of Ownership\n"
    "Having opened this chest enables you to receive a very special present from Santa this year. "
    "Deed does not need to be presented and will not have any effect for other adventurers if passed on."
)

# Four precise Wiki coordinates and retained locations for
# the screenshot-only sites. Keep the order stable for durable credit bits.
BASINS = {
    "dwacatra": (32597, 31900, 14),
    "hero-cave": (33229, 31639, 13),
    "magician-quarter": (32824, 31032, 8),
    "morguthis-tomb": (33192, 32690, 11),
    "drefia": (33018, 32442, 7),
    "forbidden-lands": (33021, 32556, 7),
    "formorgar-glacier": (32117, 31158, 1),
    "hellgate": (32675, 31647, 10),
    "plains-of-havoc": (32734, 32296, 7),
    "ramoa": (31932, 32567, 7),
}
TORCH = (32439, 31853, 12)
REWARD = (32441, 31848, 12)
ALL = (32443, 31853, 12)
MOUNT = (32436, 31851, 12)
YALAHAR = (32893, 31088, 7)
YALAHAR_RETURN = (32893, 31089, 7)
TEMPLE_LANDING = (32440, 31852, 12)
TEMPLE_EXIT = (32446, 31851, 12)


def amount(item, count=1):
    return {"item": f"oteryn:item.tibia.i{item}", "count": count}


def reward(item, contents=(), additional=()):
    return {**amount(item), "contents": [amount(*pair) for pair in contents],
            "additional": [amount(*pair) for pair in additional]}


def generate():
    records = json.loads((ROOT / DEFINITIONS).read_text())["records"]
    index, definition = next((i, row["definition"]) for i, row in enumerate(records)
                             if row["definition"]["identity"]["key"] == QUEST)
    digest = hashlib.sha256(json.dumps(definition, sort_keys=True, separators=(",", ":"),
                                      ensure_ascii=False).encode()).hexdigest()
    sources = [f"canonical:{DEFINITIONS}:1#/records/{index}/definition:sha256:{digest}", WIKI]
    placements = ROOT / "content/world/placements"
    palette = [row["source_item_id"] for row in json.loads(
        (placements / "index.json").read_text())["palette"]]

    walkable = {
        row["client_projection"]["value"]["appearance_id"]
        for shard in (ROOT / "content/world/terrain").glob("terrain-*.json")
        for row in json.loads(shard.read_text())["records"]
        if row["walkable"].get("value") is True
    }

    def retained_tile(cell):
        x, y, z = cell
        path = placements / f"region-z{z:02}-x{x // 256:03}-y{y // 256:03}.b3"
        tile = next(t for _, tiles in decode_region(path.read_bytes())[3] for t in tiles
                    if t[:2] == (x, y) and not t[3] and t[5])
        if palette[tile[5][0][0]] not in walkable:
            raise ValueError(f"Lightbearer cell {cell} has unwalkable terrain")
        return tile

    retained_tile(TEMPLE_LANDING)
    retained_tile(YALAHAR_RETURN)

    def position_of(cell):
        x, y, z = cell
        return {"x": x, "y": y, "floor": -z}

    def callback(name, cell, appearance, storage, message, *, added=False, **terms):
        tile = retained_tile(cell)
        position = position_of(cell)
        selector = {"position": position, "appearance": appearance}
        if not added:
            ordinal = [palette[i] for i, depth, _ in tile[5] if depth == 0].index(appearance)
            selector["native"] = {"position": position, "appearance": appearance,
                                  "ordinal": ordinal}
        return {
            "key": PREFIX + name, "quest": QUEST, "trigger": "use", "selector": selector,
            "requires_world_admission": True, "storage": [storage] if storage else [], "sources": sources,
            "lever": None, "reversible": False, "passages": [], "teleport": None,
            "offerings": [], "return_on_failure": False, "success_message": message,
            **terms,
        }

    mission = {"track": TRACK, "minimum": 0, "maximum": 2}
    callbacks = [callback(
        f"basin-{i}-{name}", cell, 9043, {**mission, "set": 1, "at_least": True},
        "You renewed the basin for three hours.", added=True,
        failure_message="You need an active torch and a basin you have not renewed this year.",
        item_on_target={**amount(9042), "selected_instance": True, "reusable": True},
    ) for i, (name, cell) in enumerate(BASINS.items())]
    callbacks.extend([
        callback("entry", YALAHAR, 8524, {**mission, "minimum": -1, "set": 0, "at_least": True},
                 "You enter the Temple of Light.", added=True,
                 teleport=position_of(TEMPLE_LANDING),
                 failure_message="The Temple of Light is closed for this event."),
        callback("exit", TEMPLE_EXIT, 8524, None, "You return to Yalahar.",
                 teleport=position_of(YALAHAR_RETURN), requires_world_admission=False),
        callback("torch", TORCH, 8524, {**mission, "set": 1, "at_least": True},
                 "Carry the magical torch to the basins within 24 hours.",
                 effects={"item_reward": reward(9042)},
                 failure_message="Torches are issued once each year while the basins are burning."),
        callback("reward", REWARD, 9625, {**mission, "set": 2},
                 "Fafnar honours your service. You are a Lightbearer.",
                 completes=True, effects={"item_reward": reward(
                     8860, [(6299, 1), (3098, 1), (6526, 50), (9058, 2), (281, 1),
                            (9057, 30), (3053, 1), (3049, 1)], [(9615, 20), (9627, 1)])},
                 failure_message="A successful world and at least one renewed basin are required."),
        callback("all", ALL, 8524, {**mission, "set": 1, "at_least": True},
                 "You earned the reward for renewing every basin.",
                 sources=[*sources, FANDOM + "The_Lightbearer/Spoiler#Rewards_for_Lighting_All_10_Basins"],
                 # Only the root can have contents. Grant the second bag and shards as siblings.
                 effects={"item_reward": reward(
                     9605, [(3098, 2), (3048, 1), (9058, 4), (6499, 50), (3036, 1),
                            (3028, 40)], [(8860, 1), (9615, 10), (9626, 1)])},
                 failure_message="Renew every basin on a successful world to claim this reward."),
        callback("deed", MOUNT, 8524, {"track": DEED, "minimum": -1, "maximum": 0, "set": 1},
                 "You received the Blazebringer deed.",
                 sources=[*sources, FANDOM + "Deed_of_Ownership_(Book)", FANDOM + "Document_(Certificate)"],
                 effects={"item_reward": {
                              **reward(9604, [(637, 1)]),
                              "text": {"contents": [{"index": 0, "text": DEED_TEXT}]},
                          },
                          "mount_reward": {"mount": "oteryn:content.mount.blazebringer"}},
                 failure_message="This deed is awarded once for renewing every basin on a successful world."),
    ])
    return {"schema": 1, "callbacks": callbacks}


if __name__ == "__main__":
    output = ROOT / "content/quests/world-callbacks/lightbearer.json"
    output.write_text(json.dumps(generate(), indent=2) + "\n")
