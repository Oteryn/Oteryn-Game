"""Lower Beregar's Crystal railway onto the retained native map."""
from build_dialogues import PIN
from world_common import callback, position, storage

QUEST = "the_hidden_city_of_beregar"
TRACK = "oteryn:quest-progress/quest/u8_4/the_hidden_city_of_beregar/"
SCRIPT = f"{PIN}data-global/scripts/"
BRIDGE = position(32571, 31508, 9)
BANK = position(32572, 31507, 9)
WAGON = "actions_ore_wagon.lua"


def selector(at, appearance, ordinal=0):
    return {"position": at, "appearance": appearance, "ordinal": ordinal}


def item(item_id):
    return f"oteryn:item.tibia.i{item_id}"


def hammer(replacement=None):
    return {"item": item(3460), "count": 1, "replacement": None,
            "target_replacement": replacement, "reusable": True, "selected_instance": True}


def edit(remove, create=None, passable=None):
    return {"position": BRIDGE, "remove": remove, "create": create, "passable": passable}


def framework(label, source, destination, states, line):
    return callback(QUEST, label, "use", source, destination, states, WAGON, line)


def construction():
    rows = []
    for label, appearance, ordinal, stage, line, materials, edits, remove_self in (
        ("bridge-foundation", 295, 2, 4597, "39-50", [(5901, 3), (953, 3)],
         [edit(4597, 5770, True), edit(291)], True),
        ("bridge-rails", 4597, 0, 5770, "51-62", [(9114, 1), (9115, 2), (953, 3)], [], False),
    ):
        row = framework(label, selector(BRIDGE, appearance, ordinal), None,
                        [{**storage(TRACK + "ore_wagon", -1, 1, read_only=False),
                          "preserve": True}], line)
        row["sources"] = [SCRIPT + f"actions/tools/hammer.lua:{line}"]
        row["requires_world_admission"] = True
        row["world_requirements"] = [{"position": BRIDGE, "appearance": stage}]
        row["item_on_target"] = hammer(None if remove_self else 7122)
        row["effects"] = {
            "carried_inputs": [{"item": item(i), "count": count} for i, count in materials],
            "scene": {"open": edits, "close": [], "remove_self": remove_self},
        }
        row["success_message"] = "KLING KLONG!"
        rows.append(row)

    wagon = framework("bridge-crossing", selector(position(32570, 31508, 9), 7131, 2),
                      position(32578, 31507, 9),
                      [{**storage(TRACK + "ore_wagon", 1, 1, read_only=False), "preserve": True},
                       storage(TRACK + "royal_rescue", -1, 8, 2, False)], "99-115")
    wagon["requires_world_admission"] = True
    wagon["world_requirements"] = [{"position": BRIDGE, "appearance": 7122}]
    wagon["effects"] = {"scene": {
        "open": [edit(7122, 4597, False), edit(None, 291, False), edit(None, 295, False)],
        "close": [],
        "evacuate_open": [{"from": BRIDGE, "players_to": BANK, "creatures_to": BANK, "all": True}],
    }}
    wagon["success_message"] = "You safely passed the gap but your bridge collapsed behind you."
    wagon["failure_message"] = "You need to build a bridge to pass the gap."
    wagon["sources"].append("Native bridge bank for evacuation: ground 4402 at 32572,31507,9.")
    return [*rows, wagon, *rubble_routes()]


def fenrock_entrance():
    # Crystal names only the AID. The Wiki identifies a floor crack. The retained
    # native crack is directly above Crystal's recorded landing at the same x/y.
    crack = selector(position(32566, 31338, 9), 6298, 1)
    row = framework("fenrock-pick-entrance", crack, position(32566, 31338, 10),
                    [storage(TRACK + "way_to_beregar", 1, 1, 1, False)], 779)
    row["requires_world_admission"] = True
    row["item_on_target"] = {**hammer(), "item": item(3456)}
    row["sources"] = [SCRIPT + "lib/register_actions.lua:779-783",
                      "https://www.tibiawiki.com.br/index.php?oldid=450164",
                      "AID 50090 inferred from native crack 6298 above the donor landing."]
    return row


def rubble_routes():
    at = position(32619, 31514, 9)
    ore = {**storage(TRACK + "ore_wagon", 1, 1, read_only=False), "preserve": True}
    clear = framework("clear-rubble", selector(at, 5709, 3), None, [ore], 128)
    clear["requires_world_admission"] = True
    clear["sources"] = [SCRIPT + "lib/register_actions.lua:784-794",
                        "Use the retained rubble where the native map has no intact arch or wall."]
    clear["item_on_target"] = {**hammer(), "item": item(3456)}
    clear["effects"] = {"scene": {"open": [], "close": [], "remove_self": True}}
    ride = framework("wagon-rubble-crossing", selector(position(32615, 31514, 9), 7131, 2),
                     position(32624, 31514, 9), [ore, storage(TRACK + "royal_rescue", -1, 8, 3, False)],
                     "124-146")
    ride["requires_world_admission"] = True
    ride["effects"] = {"scene": {"open": [{"position": at, "remove": None, "create": 5709,
                                          "passable": False}], "close": []}}
    ride["success_message"] = "You safely passed the tunnel."
    ride["failure_message"] = "You need to remove rubble to safely pass the tunnel."
    return clear, ride


def movement(rows):
    # The AID 50092/50093 lifts sit on the donor tiles at 32611,31497 (Crystal
    # item.lua:3160-3171); the authored Beregar binding owns them.
    elevators, rows = rows[:2], rows[2:]
    assert [row["selector"]["action"] for row in elevators] == [50092, 50093]
    # The native map retains the ground at the source areas without the donor AIDs.
    anchors = [
        (32570, 31507, 9, 4407), (32617, 31514, 9, 4408),
        (32580, 31487, 9, 502),
    ]
    for row, (x, y, z, appearance) in zip(rows, anchors, strict=True):
        aid = row["selector"]["action"]
        row["selector"] = {**row["selector"], **selector(position(x, y, z), appearance),
                           "action": None}
        row["sources"].append(f"Native ground for AID {aid}: {x},{y},{z} appearance {appearance}.")
    rows[0]["success_message"] = "Use the wagon to pass the gap."
    rows[1]["success_message"] = "Use the ore wagon to pass this spot."
    return rows


def wagon_routes():
    # Exact wagon ordinals where the wagon remains. Crystal's three missing
    # station cars use the retained tracks at their original coordinates.
    routes = [
        ("bridge-east", (32577, 31508, 9, 7131, 2), (32611, 31513, 9), 3),
        ("rubble-east", (32628, 31514, 9, 7131, 2), (32652, 31507, 10), 4),
        ("third-rail", (32694, 31495, 11, 7121, 1), (32661, 31495, 13), 5),
        ("fourth-rail", (32696, 31495, 11, 7121, 1), (32704, 31507, 12), 6),
        ("city-entry", (32599, 31505, 13, 7131, 2), (32604, 31338, 11), 7),
        ("city-exit", (32603, 31339, 11, 7131, 2), (32600, 31504, 13), 8),
        ("maze-corner", (32700, 31452, 13, 7132, 3), (32604, 31338, 11), 9),
        ("broken-bridge", (32651, 31508, 10, 7131, 2), (32580, 31487, 9), 12),
        ("stairs", (32633, 31508, 10, 7131, 2), (32580, 31487, 9), 13),
        ("station", (32693, 31502, 11, 7132, 2), (32580, 31487, 9), 14),
        ("maze-return", (32688, 31472, 13, 7132, 2), (32580, 31487, 9), 15),
        ("ladder", (32683, 31508, 10, 7131, 2), (32692, 31501, 11), 16),
        ("third-return", (32662, 31496, 13, 7132, 2), (32692, 31501, 11), 17),
        ("fourth-return", (32703, 31506, 12, 7132, 3), (32692, 31501, 11), 18),
        ("second-rail", (32692, 31495, 11, 7121, 1), (32687, 31470, 13), 19),
        ("tavern-return", (32548, 31408, 11, 7131, 2), (32687, 31470, 13), 20),
        ("tehlim-return", (32700, 31449, 15, 7131, 2), (32687, 31470, 13), 21),
        ("troll-return", (32720, 31488, 15, 7131, 3), (32687, 31470, 13), 22),
    ]
    checkpoints = {
        "ladder": (-1, 8, 4), "second-rail": (-1, 8, 5),
    }
    for name, (x, y, z, appearance, ordinal), to, line in routes:
        progress = [storage(TRACK + "ore_wagon", 1, 1)]
        if name in checkpoints:
            minimum, maximum, value = checkpoints[name]
            progress = [{**storage(TRACK + "ore_wagon", 1, 1, read_only=False), "preserve": True},
                        {**storage(TRACK + "royal_rescue", minimum, maximum, value, False),
                         "set_if": value - 1}]
        row = framework("wagon-" + name, selector(position(x, y, z), appearance, ordinal),
                        position(*to), progress, line)
        row["failure_message"] = "You don't know how to use this yet."
        yield row


def broken_bridge_ladder():
    # The donor names the AID and upper landing. The retained rope ladder is
    # the nearest matching placement on the approach below the broken bridge.
    row = framework("broken-bridge-ladder", selector(position(32680, 31509, 11), 5542, 1),
                    position(32681, 31507, 10),
                    [storage(TRACK + "royal_rescue", -1, 7)], 1)
    row["sources"] = [SCRIPT + f"quests/{QUEST}/actions_ladder.lua:1-15",
                      "AID 40022 inferred from native rope ladder 5542 below the donor landing."]
    return row


def checkpoint_routes():
    checkpoints = [(32566, 31505, 9), (32611, 31513, 9), (32652, 31507, 10),
                   (32692, 31501, 11), *[(32687, 31470, 13)] * 4]
    source = selector(position(32578, 31488, 9), 7131, 2)
    for stage, destination in enumerate(checkpoints, 1):
        yield framework(f"wagon-checkpoint-{stage}", source, position(*destination),
                        [storage(TRACK + "ore_wagon", 1, 1),
                         storage(TRACK + "royal_rescue", stage, stage)], "26-35")


def maze_routes():
    levers = [
        ((32696, 31453), (32697, 31454)), ((32692, 31453), (32691, 31452)),
        ((32687, 31452), (32686, 31452)), ((32682, 31455), (32683, 31455)),
        ((32688, 31456), (32687, 31457)), ((32692, 31459), (32693, 31458)),
        ((32696, 31461), (32696, 31462)), ((32695, 31464), (32696, 31465)),
        ((32690, 31465), (32691, 31464)), ((32684, 31464), (32685, 31465)),
        ((32688, 31469), (32689, 31470)),
    ]
    for number, (rail, source) in enumerate(levers, 1):
        row = framework(f"maze-lever-{number}", selector(position(*source, 13), 8913, 1),
                        None, [], 1)
        row["sources"] = [SCRIPT + f"quests/{QUEST}/actions_levers.lua:{number + 1},22-32"]
        row["lever"] = [8913, 8914]
        row["reversible"] = True
        edits = [
            {"position": position(*rail, 13), "remove": appearance,
             "create": 7121 if appearance == 7130 else appearance + 1,
             "passable": True, "allow_missing": True}
            for appearance in range(7121, 7131)
        ]
        row["effects"] = {"scene": {"open": edits, "close": edits}}
        yield row

    def guard(x, y, appearance):
        return {"position": position(x, y, 13), "appearance": appearance}

    junction = lambda appearance: guard(32688, 31469, appearance)
    east = lambda appearance: guard(32690, 31465, appearance)
    south = lambda appearance: guard(32684, 31464, appearance)
    west = lambda appearance: guard(32682, 31455, appearance)
    common = [junction(7124), east(7125), south(7122)]
    choices = [
        ((32692, 31501, 11), [junction(7124), east(7122)]),
        ((32549, 31407, 11), [junction(7124), east(7125), south(7123)]),
        ((32579, 31487, 9), [*common, west(7124)]),
        ((32701, 31448, 15), [*common, west(7121), guard(32687, 31452, 7125),
                             guard(32692, 31453, 7126)]),
        ((32721, 31487, 15), [junction(7121), guard(32692, 31459, 7123),
                             guard(32696, 31453, 7123)]),
        ((32600, 31504, 13), [junction(7123), guard(32695, 31464, 7123)]),
    ]
    guarded = [{**first, "all": all_of, "destination": position(*destination)}
               for destination, (first, *all_of) in choices]
    ride = framework("wagon-maze", selector(position(32688, 31471, 13), 7132, 2),
                     None, [storage(TRACK + "ore_wagon", 1, 1)], "60-90,162-170")
    ride["remote_teleport"] = {**guarded[0], "alternatives": guarded[1:]}
    yield ride


def generate():
    from capture_world_the_hidden_city_of_beregar import document
    return {"schema": 1, "callbacks": [*movement(document()["callbacks"]), fenrock_entrance(), *construction(), *wagon_routes(), broken_bridge_ladder(),
                                       *checkpoint_routes(), *maze_routes()]}


if __name__ == "__main__":
    import json
    import sys
    from build_dialogues import REPO

    outputs = {
        "world-callbacks/beregar-railway.json": generate(),
        "beregar-tool-recipes.json": [{
            "key": "oteryn:quest-craft/beregar/wooden-ties",
            "ingredients": [3461, 5901],
            "outputs": [[9114, 1]],
            "ordered": True,
            "source": SCRIPT + "actions/tools/saw.lua:1-7",
        }],
    }
    for relative, document in outputs.items():
        path = REPO / "content/quests" / relative
        payload = json.dumps(document, indent=2) + "\n"
        if "--check" in sys.argv:
            if path.read_text() != payload:
                raise SystemExit(f"stale Beregar content: {relative}")
        else:
            path.write_text(payload)
