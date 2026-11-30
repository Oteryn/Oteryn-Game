"""Adventures of Galthen's literal Crystal world-use and movement bindings."""
import json
import sys

QUEST = "adventures_of_galthen_quest"
SCRIPTS = "data-global/scripts/quests/adventures_of_galthen/"
CLOCK = "oteryn:quest-progress/galthen/satchel-claimed-at"


def extend(root, rows, callback, position):
    sys.path.insert(0, str(root / "tools/content-schema/world-authoring"))
    from world_region_codec import decode_region

    world = root / "content/world/placements"
    palette = json.loads((world / "index.json").read_bytes())["palette"]

    def route(name, script, at, landing, appearance=None, trigger="use", level=None):
        row = callback(
            "galthen-" + name, QUEST, trigger, SCRIPTS + script,
            at=position(*at), appearance=appearance, teleport=position(*landing),
            teleport_effect=11,
        )
        if appearance is not None:
            x, y, z = at
            region = world / f"region-z{z:02d}-x{x // 256:03d}-y{y // 256:03d}.b3"
            ordinals = [
                ordinal for _, tiles in decode_region(region.read_bytes())[3]
                for tx, ty, _, house, _, items in tiles if (tx, ty) == (x, y) and not house
                for ordinal, (item, _, _) in enumerate(item for item in items if item[1] == 0)
                if palette[item]["source_item_id"] == appearance
            ]
            if len(ordinals) != 1:
                raise ValueError(f"Galthen source placement drift: {name}")
            row["selector"]["native"] = {
                "position": row["selector"]["position"],
                "ordinal": ordinals[0],
                "appearance": appearance,
            }
        if level is not None:
            row["minimum_level"] = level
            row["failure_message"] = f"You need at least level {level} to enter."
            row["return_on_failure"] = trigger == "step_in"
            fence(row, name)
        rows.append(row)
        return row

    def fence(row, name):
        # The existing fenced callback writer checks live Character requirements.
        row["requires_world_admission"] = True
        row["storage"] = [{
            "track": f"oteryn:quest-progress/galthen/{name}",
            "minimum": -1, "maximum": 0, "set": 0,
        }]

    tree = route("tree", "actions_galthens_tree.lua:1-19",
                 (32366, 32542, 8), (32396, 32520, 7), 3634)
    tree["requires_world_admission"] = True
    tree["state_operations"] = [{
        "track": CLOCK,
        # Crystal compares the Unix-second deadline strictly to os.time().
        "from": {"kind": "elapsed_at_least", "seconds": 30 * 24 * 60 * 60 + 1},
        "effect": {"kind": "set_now"},
    }]
    tree["effects"].update(
        item_reward={
            "item": "oteryn:item.tibia.i36813",
            "count": 1,
            "contents": [{"item": "oteryn:item.tibia.i36810", "count": 1}],
        },
        item_reward_per_use=True,
        item_reward_cooldown={"track": CLOCK, "empty_message": "Empty."},
        teleport_effect=54,
    )
    tree["success_message"] = "You have found a galthens satchel."

    route("iksupan-entrance", "actions_iksupan_entrance.lua:1-28",
          (32728, 32878, 7), (34015, 31890, 8), 39815, level=150)
    for index, (at, landing) in enumerate([
        ((32424, 32500, 10), (32405, 32497, 10)),
        ((32405, 32498, 10), (32424, 32498, 10)),
    ], 1):
        route(f"forest-{index}", "actions_yselda_entrances.lua:1-31",
              at, landing, trigger="step_in", level=250)
    for index, (at, landing) in enumerate([
        ((34038, 31726, 10), (34000, 31733, 9)),
        ((34000, 31732, 9), (34038, 31727, 10)),
    ], 1):
        route(f"iksupan-transfer-{index}", "actions_iksupan_teleports.lua:1-24",
              at, landing, 33017)
    for index, (at, landing, appearance) in enumerate([
        ((32419, 32458, 7), (32528, 32489, 11), 4457),
        ((32528, 32488, 11), (32418, 32458, 7), 18533),
    ], 1):
        name = f"yselda-shortcut-{index}"
        row = route(name, "actions_yselda_shortcut.lua:1-30", at, landing, appearance)
        fence(row, name)
        row["effects"]["requires_boss_ready"] = "oteryn:boss.megasylvan_yselda"
        row["failure_message"] = (
            "This root seems to thicken and wreathe the moment you try to grab it."
        )
