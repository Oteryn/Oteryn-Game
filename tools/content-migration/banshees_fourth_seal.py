"""Lower the pinned Crystal fourth-seal callbacks into the World registry."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / "content/quests/world-callbacks/l6-world-puzzles.json"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
SOURCE = CRYSTAL + "scripts/quests/the_queen_of_the_banshees/"
TRACK = "oteryn:quest-progress/quest/u7_2/the_queen_of_the_banshees/"
QUEST = "oteryn:quest.the_queen_of_the_banshees_quest"
ITEM = "oteryn:item.tibia.i2874"
BLOOD = 5


def cell(x, y, floor):
    return {"x": x, "y": y, "floor": -floor}


def callback(name, trigger, position, appearance, unique=None):
    return {
        "key": "oteryn:quest-callback/banshees-" + name,
        "quest": QUEST,
        "trigger": trigger,
        "selector": {
            "position": position, "unique": unique, "action": None, "appearance": appearance
        },
        "lever": None,
        "reversible": False,
        "passages": [],
        "teleport": None,
        "storage": [],
        "offerings": [],
        "return_on_failure": False,
        "failure_message": None,
    }


def main():
    altar = cell(32243, 31892, 14)
    step = callback("fourth-seal", "step_in", cell(32250, 31892, 14), 1959, 35016)
    # The current World retains the flame at top-level ordinal 1 without its UID.
    step["selector"]["native"] = {
        "position": step["selector"]["position"], "ordinal": 1, "appearance": 1959
    }
    step.update(
        teleport=cell(32261, 31849, 15),
        storage=[
            {"track": TRACK + "fourth_seal", "minimum": -1, "maximum": 0, "set": 1},
            {"track": TRACK + "fourth_seal_door", "minimum": -1, "maximum": 1, "set": 1},
        ],
        offerings=[{"position": altar, "item": ITEM, "count": 1}],
        return_on_failure=True,
        sources=[
            CRYSTAL + "startup/tables/teleport.lua:575-579",
            SOURCE + "movement-4-fourth_seal_flame.lua:3-34",
        ],
        requires_world_admission=True,
        effects={
            "offering_fluid_subtype": BLOOD,
            "offering_accepts_splash": True,
            "magic": {"position": altar, "effect": 14},
            "teleport_effect": 14,
        },
    )
    # The pinned World uses appearance 430 for the donor's sacrifice tile.
    add = callback("fourth-seal-sacrifice", "add_item", altar, 430)
    add.update(
        sources=[
            CRYSTAL + "lib/quests/the_queen_of_the_banshees.lua",
            SOURCE + "movement-4-fourth_seal_sacrifice.lua:3-16",
        ],
        effects={
            "add_item": {
                "item": ITEM,
                "fluid_subtype": BLOOD,
                "accepts_splash": True,
                "magic": [
                    {"position": cell(x, y, 14), "effect": 1}
                    for y in (31891, 31893) for x in (32242, 32243)
                ],
            },
        },
    )
    document = json.loads(TARGET.read_text())
    keys = {step["key"], add["key"]}
    rows = [entry for entry in document["callbacks"] if entry["key"] not in keys]
    index = next(i for i, row in enumerate(rows)
                 if row["key"] == "oteryn:quest-callback/banshees-fifth-seal")
    rows[index:index] = [step, add]
    document["callbacks"] = rows
    TARGET.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
