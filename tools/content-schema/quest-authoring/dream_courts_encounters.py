"""Generate Dream Courts phase entries from retained map placements and pinned donor layouts."""
import argparse
import json
from functools import lru_cache
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region, region_name

WORLD = ROOT / "content/world/placements"
OUTPUT = ROOT / "content/quests/world-callbacks/dream-courts-encounters.json"
QUEST = "oteryn:quest.the_dream_courts_quest"
DONOR = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/"
WIKI = "https://tibia.fandom.com/wiki/The_Dream_Courts_Quest/Spoiler?oldid=1197565"


def pos(x, y, z):
    return {"x": x, "y": y, "floor": -z}


@lru_cache
def region(z, rx, ry):
    palette = json.loads((WORLD / "index.json").read_bytes())["palette"]
    return {(x, y): [palette[i]["source_item_id"] for i, depth, _ in entries if depth == 0]
            for _, rows in decode_region((WORLD / region_name(z, rx, ry)).read_bytes())[3]
            for x, y, _, _, _, entries in rows}


def stack(x, y, z):
    return region(z, x // 256, y // 256)[x, y]


def selector(coordinates, appearance):
    items = stack(*coordinates)
    if items.count(appearance) != 1:
        raise ValueError(f"changed map witness at {coordinates}: {items}")
    return {"position": pos(*coordinates), "ordinal": items.index(appearance),
            "appearance": appearance}


def encounter(name, lever, lever_appearance, staging, arrival, boss, bounds, exit_at,
              duration, mechanic, scripts):
    for at in [*staging, arrival, boss, exit_at]:
        if not stack(*at):
            raise ValueError(f"missing encounter cell at {at}")
    return {
        "key": f"oteryn:quest-callback/dream-courts/{name}",
        "quest": QUEST,
        "trigger": "use",
        "selector": {"native": selector(lever, lever_appearance)},
        "lever": None,
        "reversible": False,
        "passages": [],
        "teleport": None,
        "storage": [],
        "offerings": [],
        "return_on_failure": False,
        "sources": [DONOR + f"actions/bosses_levers/{name.replace('-', '_')}.lua",
                    *[DONOR + script for script in scripts], WIKI],
        "effects": {"encounter": {
            "minimum_level": 250,
            "players": [{"from": pos(*at), "to": pos(*arrival)} for at in staging],
            "monsters": [{"creature": "oteryn:creature." + name.replace("-", "_"),
                          "position": pos(*boss)}],
            "room_min": pos(*bounds[0]),
            "room_max": pos(*bounds[1]),
            "phase": {"timed_interaction": {
                "exit": pos(*exit_at), "limit_ms": duration, "victory_grace_ms": 60_000,
                "mechanic": mechanic,
            }},
        }},
    }


def generate():
    # Source AID 23108 was stripped. Retained 8284 ground tiles trace the circuit.
    tiles = [(x, y, 13) for y in range(32553, 32571) for x in range(33607, 33628)
             if stack(x, y, 13)[0] == 8284]
    if len(tiles) != 13:
        raise ValueError(f"changed Faceless ground circuit: {tiles}")
    return {"schema": 1, "callbacks": [
        encounter("faceless-bane", (33637, 32562, 13), 9110,
                  [(x, 32562, 13) for x in range(33638, 33643)],
                  (33617, 32567, 13), (33617, 32561, 13),
                  [(33607, 32553, 13), (33627, 32570, 13)], (33616, 32523, 15),
                  900_000, {"tile_window": {
                      "tiles": [pos(*at) for at in tiles], "presses": 6,
                      "reuse_ms": 10_000, "window_ms": 60_000,
                      "resets": 4, "reset_percent": 20,
                  }}, ["quests/the_dream_courts/movements_faceless_tiles.lua",
                         "quests/the_dream_courts/creaturescripts_faceless_bane.lua"]),
        encounter("the-nightmare-beast", (32212, 32069, 15), 8911,
                  [(x, y, 15) for y in (32070, 32071) for x in range(32210, 32215)],
                  (32208, 32052, 15), (32208, 32046, 15),
                  [(32195, 32035, 15), (32220, 32055, 15)], (32211, 32084, 15),
                  1_200_000, {"curse": {
                      # No retained source pole ID. Use the central retained arena fixture.
                      "pole": selector((32207, 32040, 15), 23171),
                      "eject": pos(32213, 32083, 15),
                      "first_ms": 15_000, "second_ms": 10_000,
                      "cast_interval_ms": 2_000, "pole_reuse_ms": 10_000,
                  }}, ["quests/the_dream_courts/actions_dreamcatcher_curse.lua",
                        "quests/the_dream_courts/creaturescripts_nightmare_curse.lua",
                        "spells/monster/nightmare_beast_curse.lua"]),
    ]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    result = json.dumps(generate(), indent=2) + "\n"
    if args.check:
        if OUTPUT.read_text() != result:
            raise SystemExit(f"{OUTPUT} needs regeneration")
    else:
        OUTPUT.write_text(result)
