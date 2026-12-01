"""Materialize the source Cradle room and its exact walkable ground binding."""
import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-object-authoring"))
import summer_ground

REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
QUEST = "oteryn:quest.cradle_of_monsters"
LEVER = "data-global/scripts/actions/bosses_levers/the_monster.lua"
FIGHT = "data-global/scripts/quests/cradle_of_monsters/the_monster_fight.lua"
CALLBACKS = "content/quests/world-callbacks/cradle-encounter.json"


def pos(x, y):
    return dict(x=x, y=y, floor=-12)


def callback(key, trigger, at, lines, **fields):
    return dict(
        key="oteryn:quest-callback/cradle-of-monsters-" + key,
        quest=QUEST,
        trigger=trigger,
        selector=dict(position=at, unique=None, action=None, appearance=None),
        lever=None,
        reversible=False,
        passages=[],
        teleport=None,
        storage=[],
        offerings=[],
        return_on_failure=False,
        failure_message=None,
        sources=[f"crystal:{REVISION}:{LEVER}:{lines}"],
    ) | fields


def callbacks():
    monster = [
        ("the_monster", 33845, 32591),
        ("antenna", 33834, 32589),
        ("antenna", 33840, 32589),
        ("antenna", 33834, 32593),
        ("antenna", 33840, 32593),
        ("doctor_marrow", 33838, 32591),
    ]
    lever = callback("lever", "use", pos(33813, 32584), "1-23")
    lever["selector"].update(appearance=8911, ordinal=2)
    lever["sources"].append(f"crystal:{REVISION}:{FIGHT}:1-235")
    lever["effects"] = dict(encounter=dict(
        minimum_level=250,
        players=[{"from": pos(x, 32584), "to": pos(33831, 32591)} for x in range(33812, 33807, -1)],
        monsters=[dict(position=pos(x, y), creature="oteryn:creature." + name) for name, x, y in monster],
        room_min=pos(33828, 32584),
        room_max=pos(33846, 32598),
        phase="cradle_of_monsters",
    ))
    portals = [
        ("lever-room-entrance", pos(33792, 32581), pos(33806, 32584), "26"),
        ("lever-room-exit", pos(33804, 32584), pos(33792, 32579), "28"),
        ("boss-room-exit", pos(33829, 32591), pos(33810, 32587), "17-18"),
    ]
    rows = [callback(key, "step_in", at, lines, teleport=to) for key, at, to, lines in portals]
    return dict(schema=1, callbacks=[lever, *rows])


def outputs():
    yield from summer_ground.outputs_for(
        ROOT, {39948: 100}, "content/world/terrain/terrain-08888-08888.json",
        " Additionally the client-confirmed Cradle of Monsters room ground."
    ).items()
    yield CALLBACKS, (json.dumps(callbacks(), indent=2) + "\n").encode()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for path, data in outputs():
        dest = ROOT / path
        if args.check:
            if not dest.exists() or dest.read_bytes() != data:
                raise SystemExit(f"stale Cradle content: {path}")
        else:
            dest.write_bytes(data)
