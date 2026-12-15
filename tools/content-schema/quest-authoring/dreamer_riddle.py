"""Lower Crystal's Dreamer riddle startup bindings and movement rules."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SOURCE = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
QUEST = "scripts/quests/dreamers_challenge_quest/"


def cell(x, y, floor=-9):
    return {"x": x, "y": y, "floor": floor}


def callback(name, at, ordinal, appearance, effects, sources, destination=None):
    return {
        "key": f"oteryn:quest-callback/m07/dreamer-riddle-{name}",
        "quest": "oteryn:quest.dreamer_s_challenge_quest",
        "trigger": "step_in",
        "selector": {
            "native": {"position": at, "ordinal": ordinal, "appearance": appearance}
        },
        "lever": None,
        "reversible": False,
        "passages": [],
        "teleport": destination,
        "effects": effects,
        "storage": [],
        "offerings": [],
        "return_on_failure": destination is not None,
        "failure_message": None,
        "sources": [SOURCE + source for source in sources],
    }


def build():
    rows = []
    # Crystal ItemAction 2245 and 2246, matched to the untagged native ground
    # placements in region-z09-x128-y126.b3. STEP already handles 431/430 visuals.
    for axis, controls, lines in (
        ("row", [(32816, y) for y in range(32334, 32340)], "359-369"),
        ("column", [(x, 32332) for x in range(32818, 32824)], "370-380"),
    ):
        for index, (x, y) in enumerate(controls):
            name = f"{axis}-{index + 1}"
            cells = [
                cell(x + offset, y) if axis == "row" else cell(x, y + offset)
                for offset in range(2, 8)
            ]
            binding = f"startup/tables/item.lua:{lines}"
            rows.append(callback(
                name + "-press", cell(x, y), 0, 431,
                {"ground_scene": {"kind": "rotate", "cells": cells}},
                [binding, QUEST + "movement_riddle.lua:3-45"],
            ))
    groups = [
        {
            "cells": [cell(x, y) for y in range(y0, y0 + 3) for x in range(x0, x0 + 3)],
            "appearances": appearances,
        }
        for x0, y0, appearances in (
            (32818, 32334, [2394]),
            (32821, 32334, [2396]),
            (32818, 32337, [2395]),
            (32821, 32337, [2397, 900]),
        )
    ]
    rows.append(callback(
        "exit", cell(32826, 32347), 1, 1949,
        {
            "teleport_effect": 11,
            "scripted_teleport": True,
            "ground_scene": {"kind": "solve", "groups": groups},
        },
        ["startup/tables/item.lua:5083-5087", QUEST + "movement_riddle_teleport.lua:11-61"],
        cell(32766, 32275, -14),
    ))
    return {"schema": 1, "callbacks": sorted(rows, key=lambda row: row["key"])}


if __name__ == "__main__":
    output = ROOT / "content/quests/world-callbacks/m07-dreamer-riddle.json"
    output.write_text(json.dumps(build(), indent=2) + "\n")
