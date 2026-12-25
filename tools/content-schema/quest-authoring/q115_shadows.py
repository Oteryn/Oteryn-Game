"""Generate retained Telas and disassembler callbacks from the pinned Crystal rules."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
NPC_OUTPUT = ROOT / "content/quests/npc-callbacks/shadows-of-yalahar.json"
WORLD_OUTPUT = ROOT / "content/quests/world-callbacks/shadows-of-yalahar.json"
QUEST = "oteryn:quest.shadows_of_yalahar_quest"
TRACK = "oteryn:quest-progress/crystalserver/quest/u8_5/shadows_of_yalahar/"
SOURCE = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"


def storage(name, before, after):
    return dict(track=TRACK + name, minimum=before, maximum=before, set=after)


def item(appearance, count=1):
    return dict(item=f"oteryn:item.tibia.i{appearance}", count=count)


def reward(name, keyword, states, message, lines, *, take=(), give=None, **fields):
    return dict(
        key="oteryn:quest-reward/shadows-of-yalahar/" + name,
        quest=QUEST,
        npc="oteryn:npc.telas",
        keywords=[keyword],
        topic=0,
        next_topic=0,
        storage=states,
        requires=[],
        take=list(take),
        give=give,
        outfit=None,
        achievement=None,
        reply=[message],
        sources=[SOURCE + lines],
        **fields,
    )


def corpse_tool(name, tool, mission, creature, appearance, replacement, age, outcomes, lines, alternate=()):
    return reward(
        name, name, [storage(mission, 1, 1) | {"preserve": True}],
        "You work on the remains.", lines,
        carried_item=item(tool)["item"],
        present=[item(tool)],
        creature_target="oteryn:creature." + creature,
        corpse_target={
            "appearance": appearance,
            "maximum_age_ms": age,
            "transform": {
                "replacement": replacement,
                "alternate_races": ["oteryn:creature." + race for race in alternate],
                "magic_effect": 3,
                "outcomes": [
                    dict(chance=chance, message=message, effect=effect)
                    for chance, message, effect in outcomes
                ],
            },
        },
    )


def world_document():
    def at(x, y):
        return dict(x=x, y=y, floor=-11)

    def use(name, x, y, appearance, progress, message, lines, **terms):
        position = at(x, y)
        return dict(
            key="oteryn:quest-callback/shadows-" + name,
            quest=QUEST, trigger="use",
            selector=dict(
                position=position, appearance=appearance, unique=None, action=None,
                native=dict(position=position, ordinal=1, appearance=appearance),
            ),
            storage=[storage("mission02", 1, 1) | {"preserve": True}, progress],
            requires_world_admission=True,
            offerings=[], passages=[], reversible=False, return_on_failure=False,
            success_message=message,
            sources=[SOURCE + "scripts/quests/shadows_of_yalahar_quest/actions_mission02.lua:" + lines],
            **terms,
        )

    # The retained array's third column is red. Its source action attributes
    # are absent, so both selectors bind exact native stack entries.
    return {"schema": 1, "callbacks": [
        use(
            "m02-cannon", 32871, 31257, 2342, storage("m02_dispenser", 0, 1),
            "The red column goes offline. The core dispenser is safe to use.", "7-18,56-109",
            track_initials={TRACK + "m02_dispenser": 0},
            world_requirements=[dict(position=at(32871, 31253), appearance=9139)],
        ),
        use(
            "m02-dispenser", 32864, 31262, 9250, storage("m02_dispenser", 1, 2),
            "Take the core to Telas.", "111-141",
            effects={"item_reward": item(9249)},
        ),
    ]}


def document():
    doors = json.loads((ROOT / "tools/content-schema/world-authoring/samples/quest-door-bindings.json").read_text())
    mission2_door = next(row["track"] for row in doors["bindings"] if row["action"] == 42507)
    rows = []
    for mission, deliverable, count, request, start_lines, finish_lines in [
        (2, 9249, 1, "Bring me the Mago Mechanic Core.", "158-177", "178-189"),
        (3, 9251, 10, "I need ten Elemental Crystals.", "190-203", "204-214"),
        (4, 9233, 6, "Use this disassembler on worker golem remains. Bring me six golem parts.", "215-230", "231-241"),
    ]:
        prior = storage(f"mission{mission-1:02}", 2, 2) | {"preserve": True}
        track = f"mission{mission:02}"
        start = [prior, storage(track, 0, 1)]
        if mission == 2:
            start.append(dict(track=mission2_door, minimum=-1, maximum=-1, set=1))
        rows.append(reward(
            f"m{mission:02}-start", "mission", start,
            request, "npc/telas.lua:" + start_lines,
            give=item(9235) if mission == 4 else None,
        ))
        rows.append(reward(
            f"m{mission:02}-finish", "mission", [storage(track, 1, 2)],
            "I have the parts I need for this stage. Ask me about your next mission.",
            "npc/telas.lua:" + finish_lines, take=[item(deliverable, count)],
        ))
    rows.extend([
        corpse_tool(
            "m03-extract-crystal", 3456, "mission03", "earth_elemental", 8106, 8107, 310_000,
            [
                (90, "You find no crystal in the remains.", dict(kind="none")),
                (10, "An elemental crystal comes loose.", dict(kind="item", reward=item(9251))),
            ],
            "scripts/lib/register_actions.lua:547-556",
        ),
        corpse_tool(
            "m04-disassemble", 9235, "mission04", "worker_golem", 8888, 8889, 310_000,
            [
                (50, "The golem remains are ruined.", dict(kind="none")),
                (5, "A rat was hiding in the golem!", dict(kind="spawn", creature="oteryn:creature.rat")),
                (10, "You salvage some scrap metal.", dict(kind="item", reward=item(953))),
                (5, "An electric shock catches you!", dict(kind="energy_damage", ticks=5, damage=25, interval_ms=2000)),
                (30, "You salvage a golem part.", dict(kind="item", reward=item(9233))),
            ],
            "scripts/quests/shadows_of_yalahar_quest/golem_disassembler.lua:1-67",
            alternate=["damaged_worker_golem"],
        ),
    ])
    return {"schema": 1, "callbacks": rows}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    check = parser.parse_args().check
    for path, data in [(NPC_OUTPUT, document()), (WORLD_OUTPUT, world_document())]:
        rendered = json.dumps(data, indent=2) + "\n"
        if check:
            if path.read_text() != rendered:
                raise SystemExit(f"{path} is stale")
        else:
            path.write_text(rendered)
