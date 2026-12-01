"""Generate Secret Library phase levers, Isle of the Kings entry and room death flags."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.the_secret_library_quest"
KEY = "oteryn:quest-callback/secret-library/"
TRACK = "oteryn:quest-progress/quest/u11_80/the_secret_library/"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
WIKI = "https://tibia.fandom.com/wiki/The_Secret_Library_Quest/Spoiler?oldid=1194739"


def position(x, y, z):
    return dict(x=x, y=y, floor=-z)


def callback(name, x, y, z, appearance, sources):
    return dict(
        key=KEY + name, quest=QUEST, trigger="use",
        selector=dict(position=position(x, y, z), unique=None, action=None, appearance=appearance),
        lever=None, reversible=False, passages=[], teleport=None, storage=[], offerings=[],
        return_on_failure=False, failure_message=None, sources=sources,
    )


# Crystal scripts/actions/bosses_levers. Source placement 28888 is the
# retained lower component of the Library's Ostentatious Bookstand.
ROOMS = {
    "lokathmor": ((32720, 32749, 10), (32751, 32685, 10), (32742, 32681, 32758, 32696, 10), [
        ("lokathmor", 32751, 32689),
        ("knowledge_raider", 32747, 32684), ("knowledge_raider", 32755, 32684),
        ("knowledge_raider", 32755, 32694), ("knowledge_raider", 32747, 32694),
    ]),
    "mazzinor": ((32720, 32773, 10), (32726, 32726, 10), (32716, 32713, 32732, 32728, 10), [
        ("mazzinor", 32725, 32719),
        ("wild_knowledge", 32719, 32718), ("wild_knowledge", 32723, 32719),
        ("wild_knowledge", 32728, 32718), ("wild_knowledge", 32724, 32724),
    ]),
    "ghulosh": ((32746, 32773, 10), (32757, 32727, 10), (32748, 32713, 32763, 32729, 10), [
        ("ghulosh", 32756, 32720),
        ("bone_jaw", 32755, 32721),
        ("the_book_of_death", 32755, 32716),
    ]),
    # Crystal's specPos omits several of its own knowledge actors. The bounded
    # visit includes those source cells so reset and phase cleanup own them.
    "gorzindel": ((32746, 32749, 10), (32686, 32721, 10), (32675, 32706, 32699, 32731, 10), [
        ("gorzindel", 32687, 32715),
        ("mean_minion", 32687, 32717),
        ("malicious_minion", 32687, 32720),
        ("malicious_minion", 32687, 32708),
        ("malicious_minion", 32698, 32716),
        ("malicious_minion", 32693, 32730),
        ("malicious_minion", 32681, 32730),
        ("malicious_minion", 32676, 32716),
        ("stolen_knowledge_of_armor", 32687, 32707),
        ("stolen_knowledge_of_summoning", 32698, 32715),
        ("stolen_knowledge_of_lifesteal", 32693, 32729),
        ("stolen_knowledge_of_spells", 32681, 32729),
        ("stolen_knowledge_of_healing", 32676, 32715),
        ("stolen_tome_of_portals", 32688, 32715),
    ]),
}


def dedoras_reports():
    source = CRYSTAL + "npc/dedoras.lua:98-169"
    leads = [
        ("museum", "mo_ta", 7,
         ['I have heard that it was recently planned to expand the Museum of Tibian Arts. In the course of these activities unexpected difficulties occurred.'],
         ['This is ...', "An astonishing find to say the least! I'm certain it will help the efforts of accessing the library a lot!"]),
        ("desert", "darashia", 8,
         ['There are rumors of a mysterious statue in the desert next to Darashia. Nobody really knows the meaning of it.'],
         ["That's simply a scientific sensation. It will provide me with lots of much needed knowledge!"]),
        ("fishmen", "liquid_death", 7,
         ['Sightings of strange fishmen in Tiquanda are stirring up the region. You should be careful when investigating this. ...', 'As far as I know a scholar in Edron already dealt with fish-like creatures before.'],
         ['You brought incredible news. This book proves an invaluable clue!']),
        ("order", "falcon_bastion", 2,
         ['Our world has seen many noble knights and orders throughout the centuries. Most of them vanished a long time ago but only few under such mysterious circumstances as the Order of the Falcon. ...', 'This noble alliance of honourable knights once resided in Edron to serve the king. Legend has it they vanished practically over night. Rumor has it their disappearance is connected to a forbidden book.'],
         ['You brought incredible news. This book proves an invaluable clue!']),
        ("asuri", "asuras", 6,
         ["There's a beautiful but very dangerous palace in the Tiquandan jungle. The young women who live there are actually demons and they are luring unsuspecting mortals in there. ...", 'A lucky survivor told me about a portal at the very top of the palace that may lead to another asuri hideout.'],
         ['This is incredible! Thank you so much for digging out that hint!']),
        ("isle", "small_islands", 3,
         ['Talk to Captain Charles in Port Hope. He told me that he once ran ashore on a small island where he discovered a small ruin. The architecture was like nothing he had seen before.'],
         ['Thank you so much for your efforts to provide this valuable piece of the puzzle!']),
    ]
    report_replies = {
        "museum": ["This is ...", "An astonishing find to say the least! I'm certain it will help the efforts of accessing the library a lot!"],
        "desert": ["That's simply a scientific sensation. It will provide me with lots of much needed knowledge!"],
        "fishmen": ["You brought incredible news. This book proves an invaluable clue!"],
        "order": ["You brought incredible news. This book proves an invaluable clue!"],
        "asuri": ["This is incredible! Thank you so much for digging out that hint!"],
        "isle": ["Thank you so much for your efforts to provide this valuable piece of the puzzle!"],
    }
    rows = []
    for keyword, mission, before, start_reply, report_reply in leads:
        base = dict(quest=QUEST, npc="oteryn:npc.dedoras", keywords=[keyword],
                    topic=0, next_topic=0, take=[], give=None, outfit=None, achievement=None,
                    sources=[source, WIKI])
        track = TRACK + mission + "/questline"
        if mission == "liquid_death":
            # BLOCKED-RUNTIME: the stage-6 writer and Brokul lever gate are unavailable.
            # Preserve stage-7 hand-ins and refuse new starts without a progress write.
            base["failure_reply"] = ["The investigation into the fishmen is currently unavailable."]
        else:
            rows.append(dict(base, key=f"oteryn:quest-reward/secret-library/{keyword}-start",
                             minimum_level=250, requires_premium=True, reply=[instruction],
                             storage=[dict(track=track, minimum=-1, maximum=0, set=1),
                                      dict(track=TRACK + "questlog", minimum=-1, maximum=1, set=1)]))
        rows.append(dict(base, key=f"oteryn:quest-reward/secret-library/{keyword}-report",
                         reply=report_replies[keyword],
                         storage=[dict(track=track, minimum=before, maximum=before, set=before + 1)],
                         state_ops=[dict(track=TRACK + "library_permission",
                                         **{"from": dict(kind="between", minimum=-1, maximum=5)},
                                         effect=dict(kind="add_at_least", value=1, minimum=1))]))
    return rows


def documents():
    callbacks = []
    rules = []
    tracks = []
    for name, (lever, arrival, bounds, actors) in ROOMS.items():
        x, y, z = lever
        low_x, low_y, high_x, high_y, floor = bounds
        source = f"{CRYSTAL}scripts/actions/bosses_levers/{name}.lua"
        row = callback(name, *lever, 28888, [source, WIKI])
        row["effects"] = {"encounter": dict(
            phase="secret_library", minimum_level=250,
            players=[{"from": position(x + i, y, z), "to": position(*arrival)} for i in range(1, 6)],
            monsters=[dict(creature=f"oteryn:creature.{species}", position=position(ax, ay, floor))
                      for species, ax, ay in actors],
            room_min=position(low_x, low_y, floor), room_max=position(high_x, high_y, floor),
        )}
        callbacks.append(row)
        flag = TRACK + "library/" + name + "_defeated"
        tracks.append(dict(key=flag, initial=-1, min=-1, max=1))
        rules.append(dict(
            creature="oteryn:creature." + name, transition=f"oteryn:quest-transition/secret-library/{name}",
            room=[low_x, low_y, high_x, high_y, -floor], define_transition=True,
            effects=[{"track": flag, "default": -1, "from": {"kind": "eq", "value": -1}, "set": 1}],
            sources=[source, WIKI],
        ))

    falcon_source = CRYSTAL + "scripts/quests/the_secret_library_quest/creaturescripts_kill.lua:10-39"
    falcon = TRACK + "falcon_bastion/"
    tracks.append(dict(key=falcon + "killing_bosses", initial=-1, min=-1, max=6))
    for index, name in enumerate([
        "grand_commander_soeren", "preceptor_lazare", "grand_chaplain_gaunder",
        "grand_canon_dominus", "dazed_leaf_golem", "grand_master_oberon",
    ]):
        effects = [{"track": falcon + "killing_bosses", "default": -1,
                    "from": {"kind": "lt", "value": index + 1},
                    "set": index + 1}]
        if index == 5:
            effects.append({"track": falcon + "questline", "default": -1,
                            "from": {"kind": "lt", "value": 2}, "set": 2})
        rules.append(dict(creature="oteryn:creature." + name,
                          transition=f"oteryn:quest-transition/secret-library/{name}",
                          room=None, define_transition=True, effects=effects, sources=[falcon_source, WIKI]))
    tracks.append(dict(key=TRACK + "asuras/flamming_orchid", initial=-1, min=-1, max=1))
    for name, track, target in (
        ("brokul", TRACK + "liquid_death/questline", 7),
        ("the_flaming_orchid", TRACK + "asuras/flamming_orchid", 1),
    ):
        rules.append(dict(
            creature="oteryn:creature." + name,
            transition=f"oteryn:quest-transition/secret-library/{name}",
            room=None, define_transition=True,
            effects=[{"track": track, "default": -1,
                      "from": {"kind": "eq", "value": 6} if name == "brokul"
                      else {"kind": "lt", "value": target}, "set": target}],
            sources=[falcon_source],
        ))

    oberon = callback("oberon", 33364, 31343, 9, 2772, [
        CRYSTAL + "scripts/quests/the_secret_library_quest/the_order_of_the_falcon/actions_oberonLever.lua", WIKI,
    ])
    oberon["effects"] = {"encounter": dict(
        phase="secret_library", minimum_level=250,
        players=[{"from": position(x, 31344, 9), "to": position(33364, 31322, 9)}
                 for x in range(33362, 33367)],
        monsters=[dict(creature="oteryn:creature.grand_master_oberon", position=position(33365, 31318, 9))],
        room_min=position(33356, 31311, 9), room_max=position(33376, 31328, 9),
    )}
    callbacks.append(oberon)
    # The retained cell has neither the entry AID nor a baked teleport.
    # Keep both documented entry endpoints through the existing STEP owner.
    entrance = callback("falcon-anteroom-entry", 33310, 31325, 8, None, [
        CRYSTAL + "scripts/quests/the_secret_library_quest/the_order_of_the_falcon/movements_boss_entrance.lua:1-25",
    ])
    entrance.update(trigger="step_in", teleport=position(33329, 31331, 9),
                    return_on_failure=True, failure_teleport=position(33308, 31325, 8))
    entrance["selector"]["ordinal"] = 0
    entrance["storage"] = [dict(track=falcon + "killing_bosses", minimum=5, maximum=6,
                                set=5, read_only=True)]
    callbacks.append(entrance)
    finale_source = CRYSTAL + "scripts/actions/bosses_levers/the_scourge_of_oblivion.lua"
    finale = callback("finale", 32675, 32743, 11, 28888, [finale_source, WIKI])
    finale["effects"] = {"encounter": dict(
        phase="secret_library", minimum_level=250, monsters=[],
        players=[{"from": position(x, y, 11), "to": position(32726, 32733, 11)}
                 for x in (32676, 32677) for y in range(32741, 32746)],
        room_min=position(32712, 32723, 11), room_max=position(32738, 32748, 11),
    )}
    callbacks.append(finale)
    tracks.append(dict(key=TRACK + "library/scourge_defeated", initial=-1, min=-1, max=2))
    rules.append(dict(
        creature="oteryn:creature.the_scourge_of_oblivion",
        transition="oteryn:quest-transition/secret-library/finale",
        room=[32712, 32723, 32738, 32748, -11], define_transition=True,
        effects=[{"track": TRACK + "library/scourge_defeated", "default": -1,
                  "from": {"kind": "eq", "value": -1}, "set": 1}],
        sources=[finale_source, WIKI],
    ))
    entry = callback("scythe-entry", 32177, 31925, 7, 2028, [
        CRYSTAL + "scripts/lib/register_actions.lua:1035-1059", WIKI,
    ])
    entry.update(requires_world_admission=True, teleport=position(32515, 32535, 12))
    entry["storage"] = [
        dict(track=TRACK + "library_permission", minimum=7, maximum=7, set=7, preserve=True),
        dict(track=TRACK + "library/monument_open", minimum=-1, maximum=1, set=1),
    ]
    tracks.append(dict(key=TRACK + "library/monument_open", initial=-1, min=-1, max=1))
    entry["item_on_target"] = dict(
        item="oteryn:item.tibia.i3453", count=1, reusable=True, selected_instance=True,
        replacement=None, target_replacement=None,
    )
    callbacks.append(entry)
    postlude = dict(
        key="oteryn:quest-reward/secret-library/cerebrir-report", quest=QUEST,
        npc="oteryn:npc.cerebrir", keywords=["godbreaker", "scourge", "library"],
        topic=0, next_topic=0, completes=True, take=[], give=None, outfit=None,
        achievement="oteryn:achievement/library_liberator",
        storage=[dict(track=TRACK + "library/scourge_defeated", minimum=1, maximum=1, set=2)],
        reply=["The invasion was a diversion. While you were fighting, someone stole the knowledge of how to operate the Godbreaker."],
        sources=[CRYSTAL + "npc/cerebrir.lua", WIKI],
    )
    legacy_access = "oteryn:quest-progress/chosen/secret-library/access"
    legacy_postlude = dict(
        postlude, key="oteryn:quest-reward/secret-library/cerebrir-legacy-report", completes=False,
        storage=[*postlude["storage"], dict(track=legacy_access, minimum=1, maximum=1, set=1, preserve=True)],
    )
    postlude["storage"].append(dict(track=legacy_access, minimum=-1, maximum=0, set=0, preserve=True))
    scroll_alias = dict(
        claim="oteryn:reward-claim.quest.u11_80.the_secret_library.small_islands.parchment",
        expected_revision="reward-claim-r1", expected_source_uid=6326,
        project_position=dict(x=32013, y=32447, z=8), appearance=28828,
        native_appearance=23741, ordinal=1, sources=[
            CRYSTAL + "startup/tables/chest.lua:3034-3040",
            WIKI,
            "tools/content-schema/world-authoring/samples/quest-chest-bindings/q115-secret-library.json",
        ],
    )
    return {
        "native-reward-placement-aliases-q115.json": dict(schema=1, aliases=[scroll_alias]),
        "npc-callbacks/q115-secret-library.json": dict(schema=1, callbacks=[*dedoras_reports(), postlude, legacy_postlude]),
        "world-callbacks/q115-secret-library.json": dict(schema=1, callbacks=callbacks),
        "native-death-bindings/q115-secret-library.json": dict(
            schema=1, runtime_enabled=True, quest=QUEST, rules=rules, tracks=tracks,
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for destination, document in documents().items():
        path = ROOT / "content/quests" / destination
        output = json.dumps(document, indent=2) + "\n"
        if args.check:
            if path.read_text() != output:
                raise SystemExit(f"{path} differs from generator output")
        else:
            path.write_text(output)


if __name__ == "__main__":
    main()
