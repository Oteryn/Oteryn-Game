"""Lower the pinned Crystal Pits movement selectors to retained World placements."""

import json
import sys

QUEST = "the_pits_of_inferno_quest"
SOURCE = "data-global/scripts/quests/" + QUEST + "/movements_"
TRACK = "oteryn:quest-progress/crystalserver/pits-of-inferno/"
CIRCUIT = f"oteryn:quest-progress/chosen-source/{QUEST}/s2"
# Crystal's data-crystal/world/world.otbm carries the source UIDs stripped
# from the Global map. The seven room layouts, gate row and trap align at
# Global = Crystal + (32255, 32152), with unchanged floors and appearances.
THRONES = (
    ("infernatil", (32909, 32207, 15, 1, 5915), (32909, 32211, 15), 1, 6),
    ("tafariel", (32757, 32243, 15, 1, 5916), (32761, 32243, 15), 1, 18),
    ("verminor", (32840, 32324, 15, 1, 5915), (32840, 32327, 15), 1, 21),
    ("apocalypse", (32875, 32264, 15, 1, 5915), (32875, 32267, 15), 1, 5),
    ("bazir", (32717, 32381, 13, 2, 5915), (32745, 32385, 15), 1, 15),
    ("ashfalor", (32839, 32305, 15, 1, 5915), (32839, 32310, 15), 1, 6),
    ("pumin", (32785, 32275, 15, 1, 5915), (32785, 32279, 15), 10, 18),
)


def callbacks(root, callback, position):
    sys.path.insert(0, str(root / "tools/content-schema/world-authoring"))
    from quest_batch4 import validate_effects
    from world_region_codec import decode_region

    placements = root / "content/world/placements"
    palette = json.loads((placements / "index.json").read_bytes())["palette"]
    doors = json.loads((root / "tools/content-schema/world-authoring/samples/quest-door-bindings.json")
                       .read_bytes())["bindings"]
    (hub_track,) = {door["track"] for door in doors if door["action"] == 41017}
    (lever_track,) = {door["track"] for door in doors if door["action"] == 41018}
    regions = {}
    rows = []

    def site(x, y, z):
        shard = f"region-z{z:02}-x{x // 256:03}-y{y // 256:03}.b3"
        if shard not in regions:
            regions[shard] = {
                t[:2]: t[-1]
                for _, group in decode_region((placements / shard).read_bytes())[3]
                for t in group
            }
        return [palette[i]["source_item_id"] for i, depth, _ in regions[shard][(x, y)] if depth == 0]

    def step(name, anchor, citation, **effects):
        x, y, z, ordinal, appearance = anchor
        if site(x, y, z)[ordinal] != appearance:
            raise ValueError(f"unexpected Pits source object at {(x, y, z, ordinal)}")
        at = position(x, y, z)
        row = callback("q115/pits-" + name, QUEST, "step_in", SOURCE + citation,
                       **effects)
        row["selector"]["native"] = dict(position=at, ordinal=ordinal, appearance=appearance)
        row["return_on_failure"] = True
        rows.append(row)
        return row

    for index, (name, anchor, eject, goal, effect) in enumerate(THRONES):
        track = TRACK + "throne-" + name
        row = step("throne-" + name, anchor, "throne.lua:1-90",
                   magic=dict(position=position(*anchor[:3]), effect=effect),
                   player_speech=f"You absorb a trace of {name.capitalize()}'s power from the throne.")
        row.update(
            requires_world_admission=True,
            failure_teleport=position(*eject),
            failure_message="The throne repels you.",
            track_initials={CIRCUIT: 0},
            storage=[
                dict(track=track, minimum=9 if name == "pumin" else -1, maximum=goal-1, set=goal),
                dict(track=hub_track, minimum=-1, maximum=1, set=1, at_least=True),
                dict(track=CIRCUIT, minimum=0, maximum=len(THRONES)-1, set=1, increment=True),
            ],
        )
        gate = step("check-" + name, (32824, 32230-index, 12, 1, 1482), "check_throne.lua:1-35")
        gate["storage"] = [dict(track=track, minimum=goal, maximum=goal, set=goal, read_only=True)]
        gate["failure_message"] = "Absorb this throne’s power before taking this passage."

    for name, anchor in (
        ("hub-west", (32823, 32249, 12, 0, 409)),
        ("hub-center", (32824, 32249, 12, 0, 410)),
        ("hub-east", (32825, 32249, 12, 0, 409)),
        ("lever", (32852, 32333, 12, 0, 355)),
    ):
        shortcut = step("shortcut-" + name, anchor, "shortcuts.lua:1-29")
        shortcut["return_on_failure"] = False
        shortcut["requires_world_admission"] = True
        track = lever_track if name == "lever" else hub_track
        shortcut["storage"] = [dict(track=track, minimum=-1, maximum=1, set=1, at_least=True)]

    pumin = step("pumin-entry", (32732, 32264, 15, 1, 1949), "pumin_teleport.lua:1-22",
                 teleport_effect=10)
    pumin.update(
        teleport=position(32786, 32308, 15),
        storage=[dict(track=TRACK + "throne-pumin", minimum=9, maximum=10, set=9, read_only=True)],
        failure_message="Obtain permission from a dead bureaucrat to enter Pumin’s domain.",
    )

    trap = step("second-trap", (32826, 32273, 11, 0, 431), "second_trap.lua:1-27",
                timed_obstruction=dict(position=position(32826, 32274, 11),
                                       appearance=1772, lifetime_ms=10000),
                teleport_effect=5)
    trap["teleport"] = position(32826, 32273, 12)
    for p in [(32826, 32274, 11), (32826, 32273, 12), (32786, 32308, 15),
              *(row[2] for row in THRONES)]:
        if not site(*p):
            raise ValueError(f"missing Pits trap tile {p}")
    for row in rows:
        validate_effects(row, row["key"])
    return rows


def npc_documents(pin):
    """Use the donor's paid shortcut through the existing fenced dialogue fee owner."""
    offers, callbacks = [], []
    for number, (first_line, topic) in enumerate(((124, 6), (77, 1), (97, 4), (107, 4)), start=1):
        npc = f"oteryn:npc.a_dead_bureaucrat_{number}"
        guard = dict(track=TRACK + "throne-pumin", minimum=-1, maximum=8, set=9)
        offers.append(dict(
            npc=npc, keywords=["bribe"], topic=0, any_topic=True, next_topic=topic,
            storage=[dict(guard, set=8, preserve=True)],
            reply=["Shhh! Lower your voice! So do you want permission to enter huh? How about 10000 gold?"],
        ))
        callbacks.append(dict(
            key=f"oteryn:quest-reward/q115/pits-pumin-bribe-{number}",
            quest="oteryn:quest." + QUEST, npc=npc, keywords=["yes"], topic=topic,
            next_topic=0, storage=[guard], take=[], give=None, outfit=None, achievement=None,
            fee=dict(gold=10000, include_bank=False),
            reply=["Have fun at Pumin's Domain!"],
            failure_reply=["You don't have enough gold."],
            sources=[f"{pin}data-global/npc/a_dead_bureaucrat{number}.lua:{first_line}-{first_line+11}"],
        ))
    return {
        "content/quests/npc-callbacks/q115-pits.json": dict(schema=1, callbacks=callbacks),
        "content/quests/npc-offers/q115-pits.json": dict(schema=1, offers=offers),
    }
