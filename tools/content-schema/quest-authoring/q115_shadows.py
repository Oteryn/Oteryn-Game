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


SPOILER = "https://tibia.fandom.com/?curid=37118&oldid=1106237"
TELAS = "data-global/npc/telas.lua"
RULES = ROOT / "content/dialogues/quest-rules/quest-batch3-shadows-of-yalahar.json"
PROGRAMME = ROOT / "content/quests/npc-programmes/r4_shadows_of_yalahar.json"
SCRIPTS = ROOT / "content/quests/mechanic-tables/r4_shadows_of_yalahar.json"
CHARGES = 6
CHARGE_SOURCES = [
    SOURCE + "scripts/quests/shadows_of_yalahar_quest/movements_mission05.lua:1-28",
    SOURCE + "startup/tables/tile.lua:1004-1010",
]


def charge_generator():
    """Stepping into the generator draws one of the six charges for the player."""
    def between(name, low, high, **fields):
        return dict(check=dict(track=dict(track=TRACK + name, minimum=low, maximum=high)), **fields)

    return dict(schema=1, rows=[dict(
        kind="quest_script", key="oteryn:quest-script/shadows-of-yalahar/charge-generator",
        on=dict(step=dict(positions=[dict(x=32709, y=y, floor=-9) for y in (31193, 31194)])),
        require=[
            between("mission05", 1, 3),
            between("charge_current", -1, 0, message="You are already charged. Go deliver it first."),
        ],
        then=[dict(only_if=[], do=[
            dict(effect=dict(effect=49)),
            dict(say=dict(text="You have gained a charge!")),
            dict(credit=dict(callback="oteryn:quest-callback/shadows-m05-charge-{1}", dice=[CHARGES])),
        ])],
        sources=[*CHARGE_SOURCES, SOURCE.removesuffix("data-global/") + "src/utils/utils_definitions.hpp:104"],
    )])


def later_world():
    def contact(name, trigger, position, ordinal, appearance, states, lines, table, **fields):
        x, y, floor = position
        pos = dict(x=x, y=y, floor=floor)
        sources = [SOURCE + "scripts/quests/shadows_of_yalahar_quest/" + lines]
        if table:
            sources.append(SOURCE + "startup/tables/" + table)
        return dict(
            key="oteryn:quest-callback/shadows-" + name, quest=QUEST, trigger=trigger,
            selector=dict(position=pos, appearance=appearance, unique=None, action=None,
                          native=dict(position=pos, ordinal=ordinal, appearance=appearance)),
            storage=states, offerings=[], passages=[], reversible=False,
            sources=sources,
            **fields,
        )

    # The generator script draws one of these rows. A USE of the tile selects none of them.
    generator = dict(x=32709, y=31193, floor=-9)
    for charge in range(1, CHARGES + 1):
        yield dict(
            key=f"oteryn:quest-callback/shadows-m05-charge-{charge}", quest=QUEST, trigger="use",
            selector=dict(position=generator, appearance=9146, unique=None, action=None,
                          native=dict(position=generator, ordinal=0, appearance=9146)),
            storage=[
                dict(track=TRACK + "mission05", minimum=1, maximum=3, set=1, preserve=True),
                dict(track=TRACK + "charge_current", minimum=-1, maximum=0, set=charge),
            ],
            offerings=[], passages=[], reversible=False, return_on_failure=False,
            sources=CHARGE_SOURCES,
        )
    yield contact(
        "m11-shower", "step_in", (32880, 31290, -11), 1, 8647,
        [storage("mission11", 1, 2)], "movements_mission11.lua:18-36", "tile.lua:1011-1017",
        requires_world_admission=True, return_on_failure=False,
        success_message="You are showered by strange energy!",
    )
    # The two directions are guarded by the same active Headless mission.
    for name, y, destination in [("enter", 31274, 31271), ("leave", 31272, 31275)]:
        yield contact(
            "m12-fenrock-" + name, "step_in", (32550, y, -9), 1, 1949,
            [storage("mission12", 1, 1) | {"read_only": True}],
            "movements_mission12.lua:1-49", None,
            return_on_failure=True, teleport=dict(x=32550, y=destination, floor=-9),
        )
    # Use the native lever as a personal activation. Its global appearance must
    # remain usable for the next character, independently of this receipt.
    yield contact(
        "m13-activate", "use", (33269, 31789, -11), 2, 2773,
        [storage("mission13", 1, 1) | {"preserve": True}, storage("mission12_lever", -1, 1)],
        "actions_mission13.lua:11-38", "lever.lua:408-414",
        requires_world_admission=True, return_on_failure=False,
        success_message="The golem comes to life.",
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
    # The Dark Cathedral controls share the document but have a separate owner.
    retained = [row for row in json.loads(WORLD_OUTPUT.read_text())["callbacks"]
                if row["key"].startswith("oteryn:quest-callback/dark-cathedral-")]
    return {"schema": 1, "callbacks": [
        *retained,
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
        *later_world(),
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
                (5, "An electric shock catches you!", dict(kind="energy_damage", ticks=4, damage=25, interval_ms=2000)),
                (30, "You salvage a golem part.", dict(kind="item", reward=item(9233))),
            ],
            "scripts/quests/shadows_of_yalahar_quest/golem_disassembler.lua:1-67",
            alternate=["damaged_worker_golem"],
        ),
    ])
    rows[-1]["sources"].insert(0, SPOILER)
    return {"schema": 1, "callbacks": rows}


def telas_programme():
    """Source NPC rules use the same mission and door tracks as the World."""
    tracks = {}
    rules = []

    def source(lines):
        return SOURCE + "npc/telas.lua:" + lines

    def declare(name, maximum, lines, initial=0):
        tracks[name] = dict(key=TRACK + name, quest=QUEST, initial=initial,
                            min=initial, max=maximum, sources=[source(lines)])

    def guard(name, value, op="eq", **extra):
        return dict(kind="storage", track=TRACK + name, op=op, value=value, **extra)

    def put(name, value):
        return dict(kind="set", track=TRACK + name, value=value)

    def rule(name, lines, guards, effects, reply, *, word="mission", **fields):
        rules.append(dict(
            key="oteryn:quest-npc/shadows-of-yalahar/" + name, quest=QUEST,
            npc="oteryn:npc.telas", trigger="say", keywords=[word], keyword_mode="exact",
            guards=guards, reply=[reply], effects=effects, sources=[source(lines)], **fields,
        ))

    def start(number, previous, lines, text):
        name = f"mission{number:02}"
        door = f"door_{number:02}"
        declare(door, 1, lines)
        rule(f"m{number:02}-start", lines,
             [guard(f"mission{number-1:02}", previous), guard(name, 0)],
             [put(name, 1), put(door, 1)], text)

    def exchange(appearance):
        thing = item(appearance)
        return dict(kind="item", op="ge", **thing), dict(kind="take_item", **thing)

    declare("mission04", 2, "231-241")
    declare("mission05", 4, "242-305")
    start(5, 2, "242-255", "Walk through the charge generator in the Alchemist Quarter. Bring me charges A, B and C, one at a time.")
    declare("charge_current", 6, "55-57", -1)
    active = guard("mission05", 1, "between", maximum=3)
    rule("m05-empty", "258-262", [active, guard("charge_current", 0, "le")], [],
         "You are not charged yet. Go find the charge generator in the alchemists' quarter and come back to me.")
    # The machine owns the draw. Never choose a charge on the player's behalf.
    platinum, unit = json.loads((ROOT / "content/items/coins.json").read_text())["platinum"]
    for number, letter in enumerate("ABCXYZ", 1):
        carrying = [active, guard("charge_current", number)]
        clear = put("charge_current", -1)
        if number <= 3:
            flag = "charge_delivered_" + letter.lower()
            declare(flag, 1, "266-292")
            for step in (1, 2, 3):
                rule(f"m05-keep-{letter.lower()}-{step}", "266-292",
                     [guard("mission05", step), guard("charge_current", number), guard(flag, 0)],
                     [put(flag, 1), put("mission05", step + 1), clear],
                     f"Excellent! That is the {letter}-charge we needed.")
            carrying.append(guard(flag, 1))
        gold = {"X": 1500, "Y": 1200}.get(letter, 900)
        rule("m05-sell-" + letter.lower(), "266-305", carrying,
             [clear, dict(kind="give_item", item=platinum, count=gold // unit)],
             f"I can sell that {letter}-charge to other researchers. Your share is {gold} gold.")

    for n, appearance, label, location, begin, end in [
        (6, 9247, "Golem Blueprint", "Factory Quarter", "306-311", "312-322"),
        (7, 9252, "Old Power Core", "Alchemist Quarter", "323-328", "329-339"),
        (8, 9248, "Stabilizer", "Sunken Quarter", "340-348", "349-359"),
    ]:
        name = f"mission{n:02}"
        declare(name, 2, end)
        start(n, 4 if n == 6 else 2, begin, f"Bring me the {label} from the {location}.")
        has_item, take = exchange(appearance)
        effects = [take, put(name, 2)]
        # Fandom 1106237 M06 closes the blueprint room on hand-in.
        if n == 6:
            effects.append(put("door_06", 0))
        rule(f"m{n:02}-finish", end, [guard(name, 1), has_item], effects,
             f"Thank you for the {label}. Ask me about your next mission.")

    declare("mission09", 3, "360-384")
    start(9, 2, "360-374", "Read the Yalahari folios in the library and use the inkwell to record the ritual.")
    rule("m09-finish", "375-384", [guard("mission09", 2)], [put("mission09", 3)],
         "Impressive! You have reconstructed the ritual.")

    declare("mission10", 4, "385-436")
    # Only consume a server-drawn order. The six IDs follow mission10ItemKeys,
    # not the declaration order of the Lua table.
    state = "mission10_state"
    declare(state, 1, "385-436", -1)
    orders = []
    for step, ordinal in enumerate(("first", "second", "third"), 1):
        order = f"mission10_order{step}"
        orders.append(order)
        declare(order, 6, "87-115", -1)
        ready = [guard("mission10", step), guard(state, 0)]
        rule(f"m10-ready-{step}", "413-418", ready, [],
             f"Are you up to your {ordinal} assignment?")
        for idx, (appearance, request) in enumerate([
            (9239, "a Worm Queen Tooth from deeper Fibula"),
            (9237, "a Shadow Orb from the Dark Cathedral"),
            (9241, "a Bloodkiss flower from Shadowthorn"),
            (9236, "an Animal Fetish from the Orcland"),
            (9238, "Dark Essence from beneath Drefia"),
            (9240, "a Deep Crystal from under Ab'Dendriel"),
        ], 1):
            chosen = guard(order, idx)
            has_item, take = exchange(appearance)
            rule(f"m10-assign-{step}-{idx}", "534-545", [*ready, chosen],
                 [put(state, 1)], f"Bring me {request}.", word="yes")
            rules[-1]["sources"].append(source("59-90"))
            rule(f"m10-deliver-{step}-{idx}", "418-435",
                 [guard("mission10", step), guard(state, 1), chosen, has_item],
                 [take, put(state, 0), put("mission10", step + 1)],
                 "Thank you for the ingredient. Ask me about your mission.")
            rules[-1]["sources"].append(source("59-90"))
    rule("m10-finish", "407-414", [guard("mission10", 4), guard(state, 0)],
         [put(key, -1) for key in [*orders, state]],
         "Finally! You have brought all the ingredients we need! We can talk about your next mission whenever you like.")
    declare("mission11", 3, "437-457")
    start(11, 4, "437-454", "Use the electric shower in the Factory Quarter, then report back to me.")
    rules[-1]["guards"].append(guard(state, -1))
    rule("m11-report", "455-457", [guard("mission11", 2)], [dict(kind="set_topic", value=4)],
         "Are you ready to receive the amplifying charge?")
    declare("mission12", 2, "458-468")
    rule("m11-amplify", "546-555", [guard("mission11", 2), guard("mission12", 0)],
         [put("mission11", 3), put("mission12", 1), dict(kind="set_topic", value=0)],
         "The charge should let you enter the complex beneath Fenrock. Bring me a Golem Head.",
         word="yes", topics=[4])

    # Fandom 1106237 M12 specifies five platinum and one real hour. Crystal
    # line 465 also records the hour alongside its shortened test delay.
    timer = "mission12_timer"
    declare(timer, 9223372036854775807, "458-505")
    has_head, take_head = exchange(9255)
    rule("m12-head", "458-468", [guard("mission12", 1), has_head],
         [take_head, put("mission12", 2), dict(kind="give_item", item=platinum, count=5),
          dict(kind="set_now_plus", track=TRACK + timer, value=3600)],
         "The head! Give me one Tibian day to prepare the golem for activation.")
    declare("mission13", 2, "498-524")
    declare("door_lab", 1, "498-505")
    declare("door_final", 1, "506-521")
    declare("mission12_lever", 1, "506-521", -1)
    waiting = [guard("mission12", 2), guard("mission13", 0), guard(timer, 0, "gt")]
    rule("m13-wait", "470-497", [*waiting, dict(kind="storage_time", track=TRACK + timer, op="gt")],
         [], "You have returned too early. I still need time to prepare the golem.")
    rule("m13-start", "498-505", [*waiting, dict(kind="storage_time", track=TRACK + timer, op="le")],
         [put("mission13", 1), put("door_lab", 1), put(timer, 0)],
         "Meet me downstairs in my laboratory. You shall have the honour of activating the golem.")
    rule("m13-instructions", "506-524", [guard("mission13", 1), guard("mission12_lever", -1)],
         [], "Use the lever next to me to activate the golem.")
    rule("m13-finish", "506-521",
         [guard("mission13", 1), guard("mission12_lever", 1), guard("door_final", 0)],
         [put("mission13", 2), put("door_final", 1),
          dict(kind="achievement", name="Golem in the Gears"), dict(kind="experience", amount=25000)],
         "It is alive! My laboratory is open to you. Take the Golem Wrench from the chest near the Modified Gnarlhounds.",
         completes=True)
    return dict(schema=1, quest=QUEST, tracks=[tracks[key] for key in sorted(tracks)], rules=rules,
                source_files=[dict(path=TELAS, revision=SOURCE.split(":")[1],
                                   sha256="e2b9cfe0c05a0cbb27b60c8bd0782d53fbed8817ec89501c73a141ec5204cdd0")])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    check = parser.parse_args().check
    for path, data in [
        (NPC_OUTPUT, document()), (WORLD_OUTPUT, world_document()), (RULES, telas_programme()),
        (SCRIPTS, charge_generator()),
        (PROGRAMME, dict(schema=1, rows=[dict(kind="runtime", quest=QUEST)])),
    ]:
        rendered = json.dumps(data, indent=2) + "\n"
        if check:
            if path.read_text() != rendered:
                raise SystemExit(f"{path} is stale")
        else:
            path.write_text(rendered)
