"""Generate the Nimmersatt world callbacks and the existing ferry correction."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
QUEST = "oteryn:quest.authored.nimmersatt_s_lair"
WORLD = "nimmersatts_lair"
DOCK = (32259, 31643)
LANDING = (32373, 31598)
CATALOGUES = ROOT / "content/encounters/world-changes"
SOURCE = "tibia_fandom:104492:1058810; tibia_fandom:103960:1082105; Oteryn Carlin-shore placement"


def position(xy):
    return dict(zip(("x", "y", "floor"), (*xy, -7), strict=True))


def callback(name, xy, appearance, phase=None, **extra):
    row = dict(
        key=f"oteryn:quest-callback/nimmersatt-{name}",
        quest=QUEST,
        trigger="use",
        selector=dict(position=position(xy), appearance=appearance),
        lever=None,
        reversible=False,
        passages=[],
        teleport=None,
        storage=[],
        offerings=[],
        return_on_failure=False,
        failure_message=None,
        success_message=None,
        native_rule=None,
        sources=[SOURCE],
    )
    if phase:
        row.update(
            world_change=f"{WORLD}@{phase}",
            requires_world_admission=True,
            premium_required=True,
        )
    return row | extra


def mark(name):
    track = f"oteryn:quest-progress/nimmersatt/{name}"
    return dict(storage=[dict(track=track, minimum=0, maximum=1, set=1)],
                track_initials={track: 0})


def reward(item, count):
    return dict(item=f"oteryn:item.tibia.i{item}", count=count, premium=True)


def emit(path, value):
    (ROOT / path).write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def main():
    credit_path = CATALOGUES / "credited-kills.json"
    credits = json.loads(credit_path.read_text())
    credits["definitions"] = [row for row in credits["definitions"] if row["key"] != WORLD]
    credits["definitions"].append(dict(key=WORLD, kind="nimmersatt", sources=[]))
    credits["definitions"].sort(key=lambda row: row["key"])
    emit(credit_path.relative_to(ROOT), credits)

    owner_path = CATALOGUES / "owner-catalogue.json"
    owner = json.loads(owner_path.read_text())
    owner["entries"] = [row for row in owner["entries"] if row["key"] != WORLD]
    owner["entries"].append(dict(
        key=WORLD, title="Nimmersatt's Lair", quest=QUEST, status="QUALIFIED",
        evidence=[dict(path="tools/content-schema/quest-authoring/wiki_quest_facts.json",
                       locator="EN 1082105/1058810")],
        reason="World-owned invasion, shared wall hits and per-occurrence reward settlement.",
        binding=dict(callbacks="content/quests/world-callbacks/nimmersatt-lair.json"),
    ))
    owner["entries"].sort(key=lambda row: row["key"])
    emit(owner_path.relative_to(ROOT), owner)

    emit("content/quests/world-callbacks/nimmersatt-lair.json", dict(schema=1, callbacks=[
        callback("claim", (32368, 31598), 2472, 2, completes=True,
                 effects=dict(item_reward=reward(44179, 1), item_reward_per_use=True),
                 success_message="You collect a bottle of dragon breath.",
                 state_ops=[dict(
                     track="oteryn:quest-progress/nimmersatt/claimed-at",
                     **{"from": dict(kind="between", minimum=-1, maximum=9223372036854775807)},
                     effect=dict(kind="set_now"),
                 )], **mark("claimed")),
        callback("return", (32372, 31599), 7761,
                 trigger="step_in", teleport=position((DOCK[0], DOCK[1] + 1))),
        callback("snow", (32373, 31597), 611, 1,
                 effects=dict(item_reward=reward(2992, 20), item_reward_per_use=True),
                 success_message="You gather snowballs from the drift.", **mark("supplied")),
        callback("wall", (32369, 31597), 1441, 1,
                 storage=[dict(track="oteryn:quest-progress/nimmersatt/hits",
                               minimum=0, maximum=1, set=1)],
                 track_initials={"oteryn:quest-progress/nimmersatt/hits": 0},
                 item_on_target=dict(item="oteryn:item.tibia.i2992", count=1,
                                     selected_instance=True)),
    ]))
    emit("content/services/travel/nimmersatt-lair.json", [
        dict(key="oteryn:service.travel.rascalio/nimmersatts_lair", keyword="passage",
             aliases=["lair"], price=0, premium=True, x=LANDING[0], y=LANDING[1],
             floor=7, native_addition=True, world_change=WORLD),
    ])


if __name__ == "__main__":
    main()
