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


def dedoras_starts():
    source = CRYSTAL + "npc/dedoras.lua:98-169"
    # classic-quest-rewards.json owns the six reports and permission increments.
    leads = [
        ("museum", "mo_ta", ['I have heard that it was recently planned to expand the Museum of Tibian Arts. In the course of these activities unexpected difficulties occurred.']),
        ("desert", "darashia", ['There are rumors of a mysterious statue in the desert next to Darashia. Nobody really knows the meaning of it.']),
        ("fishmen", "liquid_death", ['Sightings of strange fishmen in Tiquanda are stirring up the region. You should be careful when investigating this.', 'As far as I know a scholar in Edron already dealt with fish-like creatures before.']),
        ("order", "falcon_bastion", ['Our world has seen many noble knights and orders throughout the centuries. Most of them vanished a long time ago but only few under such mysterious circumstances as the Order of the Falcon.', 'This noble alliance of honourable knights once resided in Edron to serve the king. Legend has it they vanished practically over night. Rumor has it their disappearance is connected to a forbidden book.']),
        ("asuri", "asuras", ["There's a beautiful but very dangerous palace in the Tiquandan jungle. The young women who live there are actually demons and they are luring unsuspecting mortals in there.", 'A lucky survivor told me about a portal at the very top of the palace that may lead to another asuri hideout.']),
        ("isle", "small_islands", ['Talk to Captain Charles in Port Hope. He told me that he once ran ashore on a small island where he discovered a small ruin. The architecture was like nothing he had seen before.']),
    ]
    rows = []
    for keyword, mission, replies in leads:
        base = dict(quest=QUEST, npc="oteryn:npc.dedoras", keywords=[keyword],
                    topic=0, next_topic=0, take=[], give=None, outfit=None, achievement=None,
                    sources=[source, WIKI])
        track = TRACK + mission + "/questline"
        rows.append(dict(base, key=f"oteryn:quest-reward/secret-library/{keyword}-start",
                         reply=replies,
                         storage=[dict(track=track, minimum=-1, maximum=0, set=1),
                                  dict(track=TRACK + "questlog", minimum=-1, maximum=1, set=1)]))
    return rows


def investigation_dialogues():
    # The chosen route handles daughter at stage 6 and rumours at stage 2.
    # Keep those events disjoint, even when both investigations are active.
    chosen = "oteryn:quest-progress/chosen/secret-library/stage"
    patron = "oteryn:quest-progress/quest/u11_40/cults_of_tibia/mot_a/mission"
    rows = []

    def add(name, npc, keyword, topic, next_topic, mission, before, after, lines, reply):
        state = dict(track=TRACK + mission + "/questline", minimum=before, maximum=before, set=after)
        if before == after:
            state["preserve"] = True
        sources = [CRYSTAL + f"npc/{npc}.lua:{lines}", WIKI]
        row = dict(key=f"oteryn:quest-reward/secret-library/{name}", quest=QUEST,
                   npc=f"oteryn:npc.{npc}", keywords=[keyword], topic=topic, next_topic=next_topic,
                   storage=[state], take=[], give=None, outfit=None, achievement=None,
                   reply=reply, sources=sources)
        if npc == "gareth" and before == 1:
            row["requires"] = [dict(track=patron, minimum=2, maximum=2147483647)]
            sources.append(CRYSTAL + "npc/gareth.lua:81-95")
        if name in ("daughter", "rumours"):
            reserved = 6 if name == "daughter" else 2
            for low, high, suffix in [(-1, reserved - 1, ""), (reserved + 1, 8, "-after-legacy")]:
                guard = dict(track=chosen, minimum=low, maximum=high, set=low, preserve=True)
                rows.append(dict(row, key=row["key"] + suffix, storage=[state, guard]))
        else:
            rows.append(row)

    add("daughter", "gail", "daughter", 0, 1, "asuras", 3, 4, "79-82", [
        "I always feared that I lost her. And yet, all those years, I still had a gleam of hope. I'm devastated to learn about her fate - but at least I have certainty now. Thank you for telling me.",
    ])
    add("museum-accept", "gareth", "yes", 12, 0, "mo_ta", 1, 2, "131-164", [
        "You are a true patron of the arts! I have opened the construction site for you. Start your work right now!",
    ])
    add("museum-bone", "gareth", "bone", 0, 0, "mo_ta", 4, 5, "131-164", [
        "Hmm, interesting. Several years ago I have read some books dealing with strange locking mechanisms. I think what you have found here is a bone lever of category 3.",
        "Normally this is not used because it is not secure. The production failed and the lever can always be activated as follows: back, back, up, right, left. Just have a try, it should work.",
    ])
    add("museum-extension", "gareth", "extension", 0, 11, "mo_ta", 1, 1, "131-164", [
        "It is planned to extend the MOTA. But this will take time, because our workers have faced a little problem.",
    ])
    add("museum-problem", "gareth", "problem", 11, 12, "mo_ta", 1, 1, "131-164", [
        "Well, the situation is this: We have explored a portal, I would say a very aggressive, capriciously and dangerous one. Through this gate monsters entered the construction site and attacked our workers.",
        "With enormous effort they could have been dispersed. When my fellows tried to fill up the portal, it appeared again and again. So the only thing they could do was to stop working for the moment. Are you eventually interested in further investigations?",
    ])
    add("museum-report", "gareth", "extension", 0, 0, "mo_ta", 6, 7, "131-164", [
        "You have found an inscription I would like to translate for you. The tibianus cipher was used:",
        "Those who are accorded the honour to visit this exclusive place will smash their blindness and face the truth.",
        "Astonishingly, Dedoras from Cormaya has recently asked me for these kinds of inscriptions. For sure he is able to bring light into the darkness. You should visit him.",
    ])
    add("rumours", "spectulus", "rumours", 0, 25, "liquid_death", 1, 1, "420-426", [
        "There are rumours of aggressive fishmen in northern Tiquanda. We have to find out if this is even remotely connected to the Njey.",
        "What's puzzling me is that they were sighted above ground and then retreated into a temple ruin. If we find that ruin, we could find out if there's a relation.",
        "Are you willing to help me?",
    ])
    add("rumours-yes", "spectulus", "yes", 25, 0, "liquid_death", 1, 1, "427-434", [
        "Excellent, excellent. The rumours pointed to the north of Tiquanda, a sunken temple probably half drowned in water. Return to me if you find anything interesting!",
    ])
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
                    "from": {"kind": "lt" if index == 0 else "eq", "value": 1 if index == 0 else index},
                    "set": index + 1}]
        if index == 5:
            effects.append({"track": falcon + "questline", "default": -1,
                            "from": {"kind": "eq", "value": 1}, "set": 2})
        rules.append(dict(creature="oteryn:creature." + name,
                          transition=f"oteryn:quest-transition/secret-library/{name}",
                          room=None, define_transition=True, effects=effects, sources=[falcon_source, WIKI]))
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
        "native-reward-placement-aliases/r4_q115_secret_library.json": dict(schema=1, aliases=[scroll_alias]),
        # Offers have no sources field. Fandom WIKI lines 576-578, Crystal
        # 201189f8 data-global/npc/dedoras.lua:99-103, before any branch.
        "npc-offers/r4_secret_library.json": dict(schema=1, offers=[dict(
            npc="oteryn:npc.dedoras", keywords=["search"], topic=0, next_topic=0,
            storage=[], reply=[
                "I gathered some lore on my own, but I desperately need more information that you might provide me. ...",
                "My leads are the {museum} in Thais, something strange in the Darashian {desert}, rumours about {fishmen}, an ancient {order}, the mysterious {asuri}, or a lost {isle}?",
            ],
        )]),
        "npc-callbacks/q115-secret-library.json": dict(schema=1, callbacks=[*dedoras_starts(), postlude, legacy_postlude, *investigation_dialogues()]),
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
