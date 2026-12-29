"""Bind the Crystal Chyllfroest actions to the checked-in B3 placements."""
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region
from client_appearance_reader import read_appearances
from client_map_reader import fields, single

QUESTS = ROOT / "content/quests"
DONOR = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
SCRIPTS = DONOR + "scripts/quests/tinder_box_quest_chyllfroest/"
QUEST = "oteryn:quest.tinder_box_quest_chyllfroest"
PREFIX = "oteryn:quest-callback/tinder-box/"
SEASON = {"start": [4, 1], "end": [5, 1]}
SEASON_REFUSAL = "This can only be used between April 1 and May 1."
OBEDIENCE = "oteryn:quest-progress/chosen/tinder-box/obedience"
COOLDOWN = "oteryn:quest-progress/chosen/tinder-box/claimed-at"
BRIDGE = [
    (32056, 31088), (32057, 31087), (32058, 31086), (32059, 31085),
    (32060, 31084), (32061, 31083), (32060, 31083), (32059, 31084),
    (32058, 31085), (32057, 31086), (32056, 31087),
]


def position(x, y, floor):
    return {"x": x, "y": y, "floor": floor}


def base(key, trigger, selector, sources):
    return {
        "key": PREFIX + key, "quest": QUEST, "trigger": trigger,
        "selector": selector, "lever": None, "reversible": False, "passages": [],
        "teleport": None, "storage": [], "offerings": [], "return_on_failure": False,
        "failure_message": None, "sources": sources,
    }


def build():
    placements = ROOT / "content/world/placements"
    palette = json.loads((placements / "index.json").read_bytes())["palette"]

    def tiles(floor):
        raw = (placements / f"region-z{floor:02}-x125-y121.b3").read_bytes()
        return [tile for _, sector in decode_region(raw)[3] for tile in sector]

    bridge_tiles = {(x, y): items for x, y, _, _, _, items in tiles(7)}
    if not all(bridge_tiles.get(at) for at in BRIDGE):
        raise ValueError("Chyllfroest bridge ground absent")
    rows = []
    for index, locations in enumerate((BRIDGE[:6], BRIDGE[6:]), 1):
        first, *aliases = locations
        entry = base(
            f"closed-bridge-{index}", "step_in",
            {"position": position(*first, -7), "ordinal": 0,
             "position_aliases": [position(*at, -7) for at in aliases]},
            [SCRIPTS + "movements_prohibit_entry.lua:9-25",
             DONOR + "startup/tables/item.lua:3087-3103"],
        )
        entry.update(
            teleport=position(32063, 31091, -7),
            success_message="You cannot pass here outside the period from April 1st to May 1st.",
            effects={"annual_window": {**SEASON, "outside": True}, "teleport_effect": 10},
        )
        rows.append(entry)
    frozen = {}
    for x, y, _, house, _, items in tiles(8):
        for ordinal, (index, _, attrs) in enumerate(row for row in items if not row[1]):
            if palette[index]["source_item_id"] != 20358:
                continue
            if house or attrs:
                raise ValueError("frozen Ursagrodon base must be bare")
            frozen.setdefault(ordinal, []).append((x, y))
    if sum(map(len, frozen.values())) != 8:
        raise ValueError("expected eight frozen Ursagrodon placements")
    for ordinal, locations in sorted(frozen.items()):
        first, *aliases = sorted(locations)
        for stage in (20358, 20359, 20360):
            stem = f"ice-{ordinal}-{stage}"
            for success in (False, True):
                final = success and stage == 20360
                terminal = final or not success
                suffix, peer = ("melt", "crack") if success else ("crack", "melt")
                row = base(
                    f"{stem}-{suffix}", "use",
                    {"position": position(*first, -8), "ordinal": ordinal, "appearance": stage,
                     "position_aliases": [position(*at, -8) for at in aliases]},
                    [SCRIPTS + "actions_ursagrodon.lua:22-62"],
                )
                row.update(
                    storage=[{"track": OBEDIENCE, "minimum": -1, "maximum": 0, "set": int(final)}],
                    requires_world_admission=True, failure_message=SEASON_REFUSAL,
                    item_on_target={"item": "oteryn:item.tibia.i20355", "count": 1,
                                    "selected_instance": True, "reusable": not terminal},
                    effects={
                        "annual_window": SEASON,
                        "transform": 20361 if terminal else stage + 1,
                        "random_outcome": {"peer": f"{PREFIX}{stem}-{peer}",
                                           "percent": 10 if success else 90,
                                           "base_appearance": 20358},
                    },
                    success_message=(
                        "The freed ursagrodon looks at you with glowing, obedient eyes." if final
                        else "The ice cracked and the frozen creature with it." if not success
                        else "You managed to melt about half of the ice block." if stage == 20358
                        else "Only the feet of the creature are still stuck in the ice."
                    ),
                )
                if terminal:
                    row["effects"]["reset_after_ms"] = 600_000
                if final:
                    row["effects"]["mount_reward"] = {"mount": "oteryn:content.mount.ursagrodon"}
                    row["achievements"] = ["oteryn:achievement/icy_glare"]
                    row["sources"].append("https://tibia.fandom.com/wiki/Icy_Glare")
                rows.append(row)
    return {"schema": 1, "callbacks": sorted(rows, key=lambda row: row["key"])}


def write(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def movement_definitions():
    appearances = next((ROOT / "content/assets/files").glob("appearances-2dfa943b*.dat"))
    raw = appearances.read_bytes()
    objects = read_appearances(raw)
    rows = []
    for field, wire, value in fields(raw):
        if (field, wire) != (1, 2):
            continue
        appearance = {n: [(w, v)] for n, w, v in fields(value) if n in (1, 3)}
        item = single(appearance, 1, 0, "item appearance")
        if item not in (20359, 20360, 20361):
            continue
        flags = single(appearance, 3, 2, "item flags")
        if "unmove" not in objects[item].flags:
            raise ValueError("Chyllfroest replacement became movable")
        # AppearanceFlag field 15 is unsight and field 18 is take.
        attributes = {n for n, w, v in fields(flags) if w == 0 and v == 1}
        if 18 in attributes:
            raise ValueError("Chyllfroest replacement became pickupable")
        rows.append([item, "unpass" in objects[item].flags, 15 in attributes])
    if len(rows) != 3:
        raise ValueError("Chyllfroest replacement appearances absent")
    return rows


def main():
    write(QUESTS / "world-callbacks/tinder-box-appearances.json", movement_definitions())
    write(QUESTS / "world-callbacks/tinder-box.json", build())
    path = QUESTS / "authored-world-callbacks.json"
    document = json.loads(path.read_bytes())
    claim = next(row for row in document["callbacks"]
                 if row["key"] == "oteryn:quest-callback/authored-tinder-box-bones")
    claim["storage"][0]["maximum"] = 3
    claim["state_ops"] = [{"track": COOLDOWN,
                           "from": {"kind": "elapsed_at_least", "seconds": 72001},
                           "effect": {"kind": "set_now"}}]
    claim["effects"].update(annual_window=SEASON, item_reward_cycle=COOLDOWN)
    claim["failure_message"] = "The pile of bones is empty."
    claim["success_message"] = "You have found a tinder box."
    source = SCRIPTS + "actions_reward.lua:3-22"
    if source not in claim["sources"]:
        claim["sources"].append(source)
    write(path, document)

    path = QUESTS / "carried-recipes.json"
    recipes = json.loads(path.read_bytes())
    key = "oteryn:quest-craft/tinder-box/melting-horn"
    recipes = [row for row in recipes if row["key"] != key]
    recipes.append({"key": key, "ingredients": [20357, 20356], "outputs": [[20355, 1]],
                    "ordered": True, "source": SCRIPTS + "actions_tinder_box.lua:9-20"})
    write(path, sorted(recipes, key=lambda row: row["key"]))


if __name__ == "__main__":
    main()
