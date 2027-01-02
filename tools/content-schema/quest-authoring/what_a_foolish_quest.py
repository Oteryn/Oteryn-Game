"""Generate the What a Foolish Quest World and NPC callback shards."""

import argparse
import hashlib
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))

from world_region_codec import decode_region

QUEST = "oteryn:quest.what_a_foolish_quest"
TRACK = "oteryn:quest-progress/quest/u8_1/what_afoolish_quest/"
PIN = "201189f871d23597b82caf88fd611454a2ddefb8"
BOZO = f"crystal:{PIN}:data-global/npc/bozo.lua:61-800:sha256:518f1fd0e427f6d5e66c7d6ba0401db4845978f4bbc75c159d57c6738918bdbd"
CARINA = f"crystal:{PIN}:data-global/npc/carina.lua:66-89:sha256:fbcf368bddf995d0b0af70fbb4ee7dc02017ad150f7ab71db10f55a277619ba7"
FLASK = "crystal:6ebc58ad675547f3febb466bfa9bf8f1444e5c5c:data-global/scripts/lib/register_actions.lua"
BASKET = f"crystal:{PIN}:data-global/scripts/quests/what_a_foolish_quest/action_cat_basket.lua:18-39:sha256:417b31d6ae6f7ac377357e7745b32d2b220c534da8b656c3c583052b6b00410e"
SPOILER = "https://tibia.fandom.com/wiki/What_a_Foolish_Quest/Spoiler"
ACTIONS = f"crystal:{PIN}:data-global/scripts/lib/register_actions.lua:989-1176:sha256:5121124402c29aead613174c80e94e6b8d5c7db1e62ad152ad68f1280fc3df6d"
OUTFIT = "oteryn:outfit.jester"
NPC_SOURCES = {
    "ariella": "67-87:sha256:90cd51edf9d8829e054e2bfa38cbf61aa3bece945b56ceb60e9cb9a346c95a56",
    "avar_tar": "65-87:sha256:2262a6867b3a8260696ca9e08cc556ebb6362bfa28a601eede7cc7e9a89aeea3",
    "hairycles": "206-473:sha256:b2307616dfa9b6bdff899c60daf02a09980299c80b211d73c948d8681732df73",
    "hjaern": "167-219:sha256:4e9e42e8daf616fe8c5ef71cfd0a4ac0ae0ae5d7bd786c80ccb2c26286d40466",
    "lorbas": "60-78:sha256:79aa66b35fb61fa256f5a40667ddce451102210850e690733a1594df63e66642",
    "markwin": "94-117:sha256:7d00de2d3af78f0d31a3ad3b355bc3031d7a077be09fdd2dd7fc6fb8aebf76c6",
    "the_orc_king": "87-122:sha256:f3150f54d1eaa69191179ce8a78f4d8ce94d10653120f2aa8ff2b969340c5b5a",
    "simon_the_beggar": "231-252:sha256:7ad2665ab2a053412536f0dd15762c98fb07122f0db20e020180fecd89003e74",
    "wyda": "63-98:sha256:050e67f4379e4ea89c8ad0ce4c7293ef433fa4e5fec01ec1f1b08a286c7a4d14",
    "yaman": "104-136:sha256:83953a0c7968d7dc81b5a56c00e843dc7f73ab2bd188f40c9dd9f30c5829a351",
    "nah_bob": "89-107:sha256:7598ed6c02bba9fe6705c56d9b63601d3727259ead8561a4f0db3e3ca8acdb83",
    "theodore_loveless": "69-75:sha256:588116a8bc6b0075b70df240894f24bc2dfa2569663774ecb00fad8b95af1a40",
    "sam": "95-141:sha256:ed713aa63d597133355328a16e9c36d1b382c0e1d7e40dc199211f4fc4d14e6b",
    "mirabell": "66-102:sha256:aaf4f6c9db2701c8c87ef3311df4a49f7e3d9b8eb11c619b64565b1256a78c09",
}


def npc_source(npc):
    return f"crystal:{PIN}:data-global/npc/{npc}.lua:{NPC_SOURCES[npc]}"


def guard(track, value):
    return dict(track=TRACK + track, minimum=value, maximum=value)


def state(track, before, after):
    return dict(guard(track, before), set=after, preserve=before == after)


def item(item_id, count=1, fluid=None):
    result = dict(item=f"oteryn:item.tibia.i{item_id}", count=count)
    if fluid is not None:
        result["fluid_subtype"] = fluid
    return result


def basket(root):
    directory = root / "content/world/placements"
    palette = json.loads((directory / "index.json").read_bytes())["palette"]
    region = directory / "region-z09-x126-y124.b3"
    raw = region.read_bytes()
    z, _, _, sectors = decode_region(raw)
    [(x, y, ordinal)] = [
        (tile[0], tile[1], ordinal)
        for _, tiles in sectors
        for tile in tiles
        if abs(tile[0] - 32312) <= 6 and abs(tile[1] - 31745) <= 6
        for ordinal, entry in enumerate(e for e in tile[-1] if e[1] == 0)
        if palette[entry[0]]["source_item_id"] == 122
    ]
    return dict(
        key="oteryn:quest-callback/foolish-cat-basket",
        quest=QUEST,
        trigger="use",
        selector=dict(native=dict(position=dict(x=x, y=y, floor=-z), ordinal=ordinal, appearance=122)),
        requires_world_admission=True,
        requires_premium=True,
        reversible=False,
        passages=[],
        storage=[state("questline", 19, 19), state("cat_basket", 0, 1)],
        offerings=[],
        return_on_failure=False,
        effects={
            "floor_reward": item(123)["item"],
            # Kitty has no pinned creature definition. Keep the native cat model.
            "transient_spawn": dict(creature="oteryn:creature.cat", direction="south", lifetime_ms=10000),
            "magic": dict(position=dict(x=x, y=y, floor=-z), effect=3),
            "player_speech": "The queen's cat is angry!",
        },
        sources=[BASKET, f"canonical:{region.relative_to(root)}:1:sha256:{hashlib.sha256(raw).hexdigest()}"],
    )



def native_cell(root, x, y, z, appearance=None):
    directory = root / "content/world/placements"
    palette = json.loads((directory / "index.json").read_bytes())["palette"]
    path = directory / f"region-z{z:02}-x{x // 256:03}-y{y // 256:03}.b3"
    _, _, _, sectors = decode_region(path.read_bytes())
    [stack] = [tile[-1] for _, tiles in sectors for tile in tiles if tile[:2] == (x, y)]
    [(ordinal, item_id)] = [
        (ordinal, palette[entry[0]]["source_item_id"])
        for ordinal, entry in enumerate(e for e in stack if e[1] == 0)
        if (ordinal == 0 if appearance is None else palette[entry[0]]["source_item_id"] == appearance)
    ]
    return dict(position=dict(x=x, y=y, floor=-z), ordinal=ordinal, appearance=item_id)


def tool(root, slug, source, changed, stage, location, operand, *, output=None, reusable=False, destination=None):
    callback = dict(
        key="oteryn:quest-callback/foolish-" + slug, quest=QUEST, trigger="use",
        selector=dict(native=native_cell(root, *location)),
        requires_world_admission=True, requires_premium=True, reversible=False,
        passages=[], storage=[state("questline", stage, stage), *changed], offerings=[],
        track_initials={state["track"]: 0 for state in changed},
        return_on_failure=False, sources=[source], teleport=destination,
        item_on_target=dict(item=item(operand)["item"], count=1, selected_instance=True,
                            replacement=None if output is None else item(output)["item"], reusable=reusable),
    )
    if destination is not None:
        callback["use_range"] = 0
    return callback


def gather(root, name, stage, location, output, required_tool, *, sources=(BOZO,), reusable=True):
    return dict(
        key="oteryn:quest-callback/foolish-" + name, quest=QUEST, trigger="use",
        selector=dict(native=native_cell(root, *location)), requires_world_admission=True,
        requires_premium=True, reversible=False, passages=[], offerings=[],
        storage=[state("questline", stage, stage), state(name.replace("-", "_"), 0, 1)],
        track_initials={TRACK + name.replace("-", "_"): 0},
        item_on_target=dict(item=item(required_tool)["item"], count=1, selected_instance=True,
                            reusable=reusable),
        effects={"item_reward": dict(item(output), contents=[])},
        return_on_failure=False, sources=list(sources),
    )


def confiscate_pies(root, x):
    prefix = f"crystal:{PIN}:data-global/"
    return dict(
        key=f"oteryn:quest-callback/foolish-confiscate-pies-{x}", quest=QUEST,
        trigger="step_in", selector=dict(native=native_cell(root, x, 31787, 7, 103)),
        requires_world_admission=True, requires_premium=True, reversible=False,
        passages=[], offerings=[], return_on_failure=False,
        storage=[state("questline", 5, 5),
                 dict(track=TRACK + "pie_box_timer", minimum=1, maximum=9223372036854775807,
                      set=0)],
        item_on_target=dict(**item(119), on_step=True),
        effects=dict(item_reward=dict(**item(3135), contents=[]), item_reward_per_use=True),
        success_message="Stand still! These pies are confiscated!",
        sources=[prefix + "scripts/quests/what_a_foolish_quest/movements_destroy_pies.lua:3-27",
                 prefix + "startup/tables/tile.lua:244-252"],
    )


def world_callbacks(root):
    prefix = f"crystal:{PIN}:data-global/scripts/quests/what_a_foolish_quest/"
    watch = prefix + "action_watch.lua:1-25:sha256:14448e6cca3065a7bfb0a7682a2554779bde30d251cc301e909f2042a6eefe74"
    present, past = (32646, 31903, 3, 2573), (32659, 31853, 13, 2573)
    shave = gather(root, "shave-emperor", 11, (32659, 31852, 13, 114), 113, 3469,
                   sources=(ACTIONS, SPOILER))
    shave["selector"]["position"] = shave["selector"]["native"]["position"]
    shave["effects"]["ambush"] = [dict(position=dict(x=32656, y=31853, floor=-13),
                                      creatures=["oteryn:creature.dwarf_guard"])]
    return [
        basket(root),
        *(confiscate_pies(root, x) for x in (33190, 33191, 33192)),
        gather(root, "cut-leaves", 22, (32666, 32725, 7, 3744), 120, 3469,
               sources=(ACTIONS, SPOILER)),
        gather(root, "cut-flower", 1, (32349, 32361, 7, 3656), 102, 3469, reusable=False,
               sources=(BOZO, f"crystal:{PIN}:data-global/scripts/lib/register_actions.lua:1148-1156",
                        "https://tibia.fandom.com/wiki/What_a_Foolish_Quest/Spoiler#Mission_1")),
        gather(root, "collect-sulphur", 21, (32250, 32474, 10, 390), 124, 3468,
               sources=(ACTIONS, SPOILER)),
        shave,
        tool(root, "swap-crates", prefix + "action_crate.lua:1-19:sha256:0300ab7c039e73c222de55eca5a8dec61538afe0398eeaddeaef9e75d2b23630",
             [state("crate_swapped", 0, 1)], 8, (32397, 32216, 7, 116), 117, output=118),
        tool(root, "age-cloth", prefix + "action_worn_cloth.lua:1-23:sha256:336e1566e64bc091750b71027191002db28a6365ef1eafee53e52a55f93fc0ac",
             [state("old_worn_cloth", 0, 1)], 34, (33210, 32455, 1, 3515), 142, output=143),
        tool(root, "seat-cushion", prefix + "action_cushion.lua:1-22:sha256:2bffac5cd63aa06f9250fc1208ad6e0ac0b1d70139afb3a6a90894e6df4b3710",
             [state("whoopee_cushion", 0, 1)], 17, (32312, 31754, 7, 5916), 121),
        *[
            tool(root, name, watch, [state("watch_era", before, after)], 11, start, 112, reusable=True,
                 destination=dict(x=destination[0], y=destination[1], floor=-destination[2]))
            for name, start, destination, before, after in [
                ("watch-to-past", present, past, 0, 1), ("watch-to-present", past, present, 1, 0)
            ]
        ],
    ]


def npc_callbacks():
    rows = []

    def add(name, words, storage, text, *, npc="bozo", source=BOZO, topic=0,
            next_topic=0, take=(), present=(), give=None, addon=None, completes=False,
            requires=(), **effects):
        rows.append(dict(
            key="oteryn:quest-reward/foolish-" + name, quest=QUEST, npc="oteryn:npc." + npc,
            keywords=[words], topic=topic, next_topic=next_topic, storage=storage,
            requires=list(requires), requires_premium=True, take=list(take), give=give,
            present=list(present), outfit=None if addon is None else dict(outfit=OUTFIT, addons=addon),
            completes=completes, achievement=None, reply=text if isinstance(text, list) else [text],
            sources=[source], **effects,
        ))

    def offer(name, word, stage, prompt, text, changes, *, topic, start_topic=0, **kw):
        npc = kw.get("npc", "bozo")
        source = kw.get("source", BOZO)
        requires = kw.get("requires", ())
        add(name + "-offer", word, [state("questline", stage, stage)], prompt,
            npc=npc, source=source, topic=start_topic, next_topic=topic, requires=requires)
        written = {row["track"] for row in changes}
        kw["requires"] = [requirement for requirement in requires if requirement["track"] not in written]
        add(name, "yes", changes, text, topic=topic, **kw)

    source = SPOILER
    add("join-offer", "join", [state("questline", 0, 0)], "Do you wish to become a jester and join the fools guild?",
        next_topic=100, source=source)
    add("join-confirm", "yes", [state("questline", 0, 0)], [
            "So you want to make a total fool of yourself? Fine with me, but note that becoming a real fool means more than being just an ordinary fool ...",
            "You will have to master a whole series of challenging, lengthy and, above all, totally foolish quests ...",
            "Are you sure you want to waste a part of your limited lifetime on a quest that makes a fool of yourself and which might award you with the prestigious title of a grand fool in a far away future?",
        ], topic=100, next_topic=99, source=source)
    add("join", "yes", [state("questline", 0, 1), state("mission1", 0, 1)], [
            "What a foolish decision! You are indeed a worthy candidate! But let's talk about business ...",
            "Being a jester is not just about telling jokes. A good jester heavily relies on requisites ...",
            "Getting some requisites will be your first job. First of all we need a good supply of water squirt flowers ...",
            "I'm making them on my own in my spare time but I need the right material. South of Thais, next to the Whiteflower Temple, you will find the ideal flowers ...",
            "Take a kitchen knife, cut the thickest and healthiest flower and bring it here. Then talk to me about your mission.",
        ], topic=99, source=source)

    # Crystal's Questline values are retained so saved source stages can resume.
    stages = [
        (1, 2, "mission1", 1, 2, "Bring me the flower from the temple.", [item(102)], None, None, None),
        (2, 3, "mission2", 0, 1, "Fill this vial with fumes from a freshly slain slime.", [], item(135), None, None),
        (3, 4, "mission2", 1, 2, "Do you have the slime fumes?", [item(107)], None, None, None),
        (4, 5, "mission3", 0, 1, "Ask Mirabell in Edron for twelve pies.", [], None, None, None),
        (5, 6, "mission3", 1, 2, "Do you have the box of pies?", [item(119)], None, None, None),
        (6, 7, "mission4", 0, 1, "Bring eighteen vials of wine for a prank on Xodet.", [], None, None, None),
        (7, 8, "mission4", 1, 2, "Do you have the wine?", [item(2874, 18, 2)], item(117), None, None),
        (8, 9, "mission4", 2, 3, "Have you swapped Xodet's crate?", [item(118)], None, None, None),
        (9, 10, "mission5", 0, 1, "Look for a magical watch in Triangle Tower.", [], None, None, None),
        (10, 11, "mission5", 1, 2, "Have you found the magical watch?", [], None, 112, None),
        (11, 12, "mission5", 2, 3, "Did you shave the emperor's beard?", [item(113)], None, None, None),
        (13, 14, "mission6", 0, 1, "Bring four pieces of minotaur leather.", [], None, None, None),
        (14, 15, "mission6", 1, 2, "Have you brought the leather?", [item(5878, 4)], None, None, None),
        (15, 16, "mission6", 2, 3, "Do you have spider silk for the cushion?", [item(5879)], None, None, None),
        (16, 17, "mission6", 3, 4, "Use this cushion on Queen Eloise's throne in Carlin.", [], item(121), None, None),
        (17, 18, "mission6", 4, 5, "Did you put the cushion on the seat?", [], None, None, "whoopee_cushion"),
        (18, 19, "mission7", 0, 1, "Find the queen's cat basket, then take what you find to Carina.", [], None, None, None),
        (19, 20, "mission7", 1, 2, "Did you frighten Carina with the toy mouse?", [], None, None, "scared_carina"),
        (20, 21, "mission8", 0, 1, "Use a spoon at an inactive lava hole in the tunnel to Fibula and bring me the sulphur.", [], None, None, None),
        (21, 22, "mission8", 1, 2, "Have you collected the sulphur?", [item(124)], None, None, None),
        (22, 23, "mission8", 2, 3, "Do you have the leaves with you?", [item(120)], None, None, None),
        (23, 24, "mission8", 3, 4, "Offer this cigar to Theodore Loveless.", [], item(141), None, None),
        (24, 25, "mission8", 4, 5, "Did Theodore accept the cigar?", [], item(895), None, "cigar"),
        (25, 26, "mission9", 0, 1, "Collect warm blood from a freshly slain stalker.", [], item(135), None, None),
        (26, 27, "mission9", 1, 2, "Do you have the stalker blood?", [item(125)], item(135), None, None),
        (27, 28, "mission9", 2, 3, "Did you collect ink from a fresh quara constrictor?", [item(126)], None, None, None),
        (28, 29, "mission9", 3, 4, "Ask Sam for 2000 steel shields. Use this inkwell on his contract and give it back to him.", [], item(127), None, None),
        (29, 30, "mission9", 4, 5, "Did Sam sign the contract?", [], None, None, "contract"),
        (30, 31, "mission10", 0, 1, "Will you deliver ten exploding confetti cookies for me?", [], item(130, 10), None, None),
        (31, 32, "mission10", 1, 2, "Have you delivered all ten cookies?", [], None, None, None),
        (32, 33, "mission11", 0, 1, "Bring five pieces of white cloth.", [], None, None, None),
        (33, 34, "mission11", 1, 2, "Do you have the white cloth?", [item(5909, 5)], item(142), None, None),
        (34, 35, "mission11", 2, 3, "Did you age the cloth at the altar on the Plague Spike?", [item(143)], item(144), None, None),
        (35, 36, "mission11", 3, 4, "Did you frighten Kazzan in your mummy disguise?", [], item(894), None, "scared_kazzan"),
    ]
    direct = {2, 4, 6, 9, 13, 16, 18, 20, 23, 25, 28, 32}
    recipients = (
        "ariella", "avar_tar", "hairycles", "hjaern", "lorbas", "markwin",
        "orc_king", "simon_the_beggar", "wyda",
    )
    cookie_list = ("Deliver one cookie each to Avar Tar, Simon the Beggar, Ariella, Lorbas, "
                   "King Markwin, Hjaern, Wyda, Hairycles and the Orc King. "
                   "Give the last to either Yaman or Nah'Bob. Ask for the list again if you forget.")
    add("delivery-list", "list", [state("questline", 31, 31)], cookie_list, source=SPOILER, next_topic=310)
    add("delivery-report", "mission", [state("questline", 31, 31)],
        "Have you delivered all ten cookies?", topic=310, next_topic=131,
        requires=[guard("cookie_delivery/" + recipient, 1) for recipient in recipients[:8]])
    for before, after, mission, old, new, prompt, take, give, present, required in stages:
        changes = [state("questline", before, after), state(mission, old, new)]
        if before in (9, 18):
            changes.append(state("triangle_tower_door" if before == 9 else "queen_eloise_cat_door", 0, 1))
        requires = [guard(required, 1)] if required else []
        if before == 29:
            requires = [guard("contract", 2)]
        if before == 31:
            requires = [guard("cookie_delivery/" + recipient, 1) for recipient in recipients[:8]]
            changes.extend(state("cookie_delivery/" + recipient, 1, 1) for recipient in recipients[8:])
            changes.append(state("cookie_delivery/djinn", 1, 1))
        name = f"stage-{before:02}"
        options = dict(take=take, present=[] if present is None else [item(present)],
                       give=None if give is None else dict(give, contents=[]),
                       requires=requires, addon={24: 1, 35: 2}.get(before), completes=before == 35)
        if before in direct:
            add(name, "mission", changes, prompt, **options)
        else:
            reply = "The guild has recorded your work."
            if before == 5:
                reply = "Excellent! You've earned the title Fool in Training. Ask me for your next mission."
            if before == 7:
                reply = "Use this crate on the delivery outside Xodet's shop in Thais. Bring back the exchanged crate."
            if before == 10:
                reply = ("Stand at the head of the emperor's bed in Kazordoon and use the watch. "
                         "Shave the sleeping emperor with a kitchen knife and use the watch to return.")
            if before == 11:
                reply = "Ask me about the jester outfit."
            if before == 14:
                reply = "Now bring me one spider silk to sew the cushion."
            if before == 21:
                reply = "Now travel to Tiquanda and use a kitchen knife to cut some leaves of the jungle dweller bush for me. Bring them with you when you report about your mission."
            if before == 22:
                reply = "So far so good. I will prepare some nasty surprise for your next mission. Talk to me about it whenever you feel ready."
            if before == 24:
                reply = "Here is your jester staff and first addon. Ask me about your next mission."
            if before == 26:
                reply = "Use this flask on a freshly killed quara constrictor and bring me the ink."
            if before == 30:
                reply = cookie_list
            if before == 33:
                reply = "Use this bale on the altar at the top of the Plague Spike and bring it back."
            if before == 34:
                reply = "Use the mummy disguise near Kazzan and greet him within ten seconds. Then report back to me."
            if before == 35:
                reply = "You have finished the guild's final test. Here is your second jester addon."
            offer(name, "mission", before, prompt, reply, changes, topic=100 + before, **options)
            if before == 35:
                # Allow the lost-disguise answer before the scare. Only yes requires the flag.
                rows[-2]["requires"] = []

    add("lost-beard", "no", [state("questline", 11, 12), state("mission5", 2, 3)],
        "You lost his beard? At least the emperor will be surprised! Ask me about the jester outfit.",
        topic=111, requires=[guard("shave_emperor", 1)],
        inventory=[dict(item=item(113)["item"], minimum=0, maximum=0)])
    add("scare-kazzan", "hi", [state("questline", 35, 35), state("scared_kazzan", 0, 1)],
        "WAAAAAHHH!!!", npc="kazzan", requires_actor_conditions=[dict(outfit=65)],
        source=f"crystal:{PIN}:data-global/npc/kazzan.lua:59-68")
    add("lost-disguise", "no", [state("questline", 35, 35), state("lost_disguise", 0, 1)],
        "Here is a replacement disguise. Try again, fool!", topic=135,
        requires=[guard("scared_kazzan", 0)], give=dict(item(144), contents=[]),
        inventory=[dict(item=item(144)["item"], minimum=0, maximum=0)])
    outfit_lines = [
        "First we will need one piece of red cloth. Do you have it with you?",
        "Ok, now we need one piece of blue cloth. Do you have one with you by chance?",
        "Ok, now we need one piece of green cloth. Do you have one with you by chance?",
        "At last we need one piece of yellow cloth. Do you have one with you by chance?",
        "That's it. Here is your jester outfit. It's admittedly a bit basic but maybe you'll earn some nice accessories soon. At least you are more fittingly dressed for your next missions now.",
    ]
    for idx, (cloth, colour) in enumerate(zip((5911, 5912, 5910, 5914), ("red", "blue", "green", "yellow"))):
        offer(f"outfit-{colour}", "jester outfit", 12, outfit_lines[idx],
              outfit_lines[idx + 1],
              [state("questline", 12, 13 if idx == 3 else 12), state("jester_outfit", idx, idx + 1)],
              source=SPOILER, next_topic=201 + idx if idx < 3 else 0,
              topic=200 + idx, take=[item(cloth)], addon=0 if idx == 3 else None,
              requires=[guard("jester_outfit", idx)])

    offer("carina-mouse", "mouse", 19, "Are you sure you saw a mouse here?",
          "Take that mouse away from me!", [state("questline", 19, 19), state("scared_carina", 0, 1)],
          npc="carina", source=CARINA, topic=2, take=[item(123)], requires=[guard("cat_basket", 1)])
    for npc, branch in [*( (npc, npc) for npc in recipients if npc != "orc_king"),
                        ("the_orc_king", "orc_king"), ("nah_bob", "djinn"), ("yaman", "djinn")]:
        delivery = "cookie_delivery/" + branch
        offer("cookie-" + npc, "cookie", 31, "Is that cookie for me?",
              "That cookie was full of confetti!",
              [state("questline", 31, 31), state(delivery, 0, 1)],
              npc=npc, source=npc_source(npc), topic=310, take=[item(130)],
              requires=[guard(delivery, 0)])

    offer("cigar", "cigar", 24, "Is that cigar for me?", "What was in that cigar?",
          [state("questline", 24, 24), state("cigar", 0, 1)],
          npc="theodore_loveless", source=npc_source("theodore_loveless"), topic=240,
          requires=[guard("cigar", 0)], take=[item(141)])
    add("sam-shields", "2000 steel shields", [state("questline", 29, 29)],
        "You want two thousand steel shields?", npc="sam", source=npc_source("sam"),
        next_topic=290, requires=[guard("contract", 0)])
    offer("sam-order", "yes", 29, "Will you sign a contract before I start?",
          "Read and sign this contract before I begin work.",
          [state("questline", 29, 29), state("contract", 0, 1)],
          npc="sam", source=npc_source("sam"), topic=291, start_topic=290,
          requires=[guard("contract", 0)], give=dict(item(129), contents=[]))
    offer("sam-signature", "contract", 29, "Have you signed the contract?",
          "The order is confirmed.",
          [state("questline", 29, 29), state("contract", 1, 2)],
          npc="sam", source=npc_source("sam"), topic=292,
          requires=[guard("contract", 1)], take=[item(128)])
    add("sign-contract", "sign contract",
        [state("questline", 29, 29), state("signed_contract", 0, 1)],
        "You sign the contract with disappearing ink.",
        npc="sam", source=f"crystal:{PIN}:data-global/scripts/quests/what_a_foolish_quest/action_contract.lua:1-21:sha256:62442e81719f3a5e475a9dca49944a3d02b6226adfa1386eed4f60ae9ef62157",
        requires=[guard("contract", 1)], carried_item=item(127)["item"], carried_target=item(129)["item"],
        take=[item(127), item(129)], give=dict(item(128), contents=[]), per_occurrence_mint=True)

    add("pie-instructions", "pies", [state("questline", 5, 5)],
        "I need 24 portions of flour for twelve pies. Ask me about flour when you have them.",
        npc="mirabell", source=npc_source("mirabell"), next_topic=53, requires=[guard("pie_buying", -1)])
    add("pie-flour", "flour", [state("questline", 5, 5)],
        "Have you brought enough flour to bake twelve pies?", npc="mirabell",
        source=npc_source("mirabell"), topic=53, next_topic=51, requires=[guard("pie_buying", -1)])
    offer("flour", "flour", 5, "Have you brought enough flour to bake twelve pies?",
          "I can bake the pies now.",
          [state("questline", 5, 5), state("pie_buying", -1, 0)],
          npc="mirabell", source=npc_source("mirabell"), topic=51,
          requires=[guard("pie_buying", -1)], take=[item(3603, 24)])
    offer("pies", "pies", 5, "Twelve pies cost 240 gold. Will you buy them?",
          "Deliver these within twenty minutes. Avoid the guards and go through the caves to Cormaya.",
          [state("questline", 5, 5), state("pie_buying", 0, -1)],
          npc="mirabell", source=npc_source("mirabell"), topic=52, requires=[guard("pie_buying", 0)],
          give=dict(item(119), contents=[]), fee=dict(gold=240, include_bank=True),
          per_occurrence_mint=True,
          state_ops=[dict(track=TRACK+"pie_box_timer", **{"from": dict(kind="any")}, effect=dict(kind="set_now"))])
    for row in rows:
        if row["key"] == "oteryn:quest-reward/foolish-stage-07-offer":
            row["keywords"].append("wine")
        elif row["key"] in ("oteryn:quest-reward/foolish-pies-offer", "oteryn:quest-reward/foolish-pie-instructions"):
            row["keywords"].append("12 pies")
        elif row["key"] == "oteryn:quest-reward/foolish-stage-05":
            row["state_ops"] = [
                dict(track=TRACK+"pie_box_timer",
                     **{"from": dict(kind="elapsed_less_than", seconds=1200)}, effect=dict(kind="set_now"))
            ]

    for stage, species, filled, reply in [
        (3, "slime", 107, "You collect the noxious fumes."),
        (26, "stalker", 125, "You collect a sample of warm blood."),
        # 126 is the special flask that does not decay; 9149 decays after 60 s (Crystal 6ebc58a).
        (27, "quara_constrictor", 126, "You collect the ink."),
    ]:
        if stage in (26, 27):
            offer(f"vial-{species}", "vial", stage,
                  "A replacement vial costs 1000 gold. Do you want one?",
                  "Here is a new vial. Use it on a fresh corpse.",
                  [state("questline", stage, stage)], topic=400 + stage,
                  source="https://tibia.fandom.com/wiki/Special_Flask_(Fools_Guild)",
                  requires=[guard(f"sample_{species}", 0)],
                  inventory=[dict(item=item(135)["item"], minimum=0, maximum=0)],
                  give=dict(item(135), contents=[]), fee=dict(gold=1000, include_bank=True),
                  repeatable=True, per_occurrence_mint=True)
            rows[-1]["sources"].append(SPOILER)
        add(f"sample-{species}", "sample",
            [state("questline", stage, stage), state(f"sample_{species}", 0, 1)],
            reply, carried_item=item(135)["item"], creature_target="oteryn:creature." + species,
            fresh_corpse=True, per_occurrence_mint=True,
            take=[item(135)], give=dict(item(filled), contents=[]))
        if species == "quara_constrictor":
            rows[-1]["fresh_corpse_alternates"] = ["oteryn:creature.quara_constrictor_scout"]
            rows[-1]["sources"].append(SPOILER)
    for row in rows:
        if row["key"].endswith("sample-slime"):
            row["reply"] = ["This mission stinks ... and now you do as well!"]
            row["sources"].extend([SPOILER, "https://tibia.fandom.com/wiki/Poison_Gas"])
            row["magic_effects"] = [dict(effect="CONST_ME_POISONAREA", damage=dict(
                key="quest.poison_gas", element="Poison", delayed=False,
                segments=[dict(count=n, amount=amount, interval_ms=5000)
                          for n, amount in [(5, 5), (5, 4), (7, 3), (10, 2), (19, 1)]]))]
        if row["key"].endswith("cookie-wyda"):
            row["sources"].append(f"crystal:{PIN}:data-global/npc/wyda.lua:52-54")
            row["magic_effects"] = [dict(effect="", damage=dict(
                key="quest.soulfire", element="Fire", delayed=True,
                segments=[dict(count=60, amount=10, interval_ms=2000)]))]
        if row["key"].endswith("cookie-the_orc_king"):
            row["greeting_encounter"] = ["oteryn:creature.orc_warlord"] * 2 + ["oteryn:creature.slime"] * 5
        if item(126)["item"] in [entry["item"] for entry in [*row["take"], row["give"] or {"item": None}]]:
            row["sources"] = [*row["sources"], FLASK]
        if row["key"].endswith("stage-25"):
            row["minimum_level"] = 40
            row["sources"].append("https://tibia.fandom.com/wiki/What_a_Foolish_Quest")
        if row["key"].endswith("stage-35"):
            row["achievement"] = "oteryn:achievement/perfect_fool"
            row["achievement_progress"] = [dict(key="oteryn:achievement/fool_at_heart", target=1)]
            row["sources"].append(SPOILER)
        if row["key"].startswith("oteryn:quest-reward/foolish-cookie-") and row["take"]:
            row["achievement_progress"] = [dict(key="oteryn:achievement/allow_cookies", target=10)]
            row["sources"].append(SPOILER)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    outputs = {
        "world-callbacks/what-a-foolish-quest.json": {"schema": 1, "callbacks": sorted(world_callbacks(ROOT), key=lambda row: row["key"])},
        "npc-callbacks/what-a-foolish-quest.json": {
            "schema": 1, "callbacks": sorted(npc_callbacks(), key=lambda row: row["key"]),
            "item_disguises": [dict(
                key="quest.mummy", item=item(144)["item"], track=TRACK+"questline", required=35,
                sources=[f"crystal:{PIN}:data-global/scripts/quests/what_a_foolish_quest/action_disguise.lua:1-13"],
                use_text="You are now disguised as a mummy for 10 seconds. Hurry up and scare the caliph!",
                speech_type=36, use_effect=0, restore_text="", appearance=65, costume_duration_ms=10000,
            )],
            "tracks": [
                dict(key=TRACK+track, quest=QUEST, initial=0, min=0, max=maximum,
                     writable=True, sources=[BOZO])
                for track, maximum in [
                    ("cookie_delivery/djinn", 1), ("pie_box_timer", 9223372036854775807),
                    ("signed_contract", 1), ("sample_slime", 1), ("sample_stalker", 1),
                    ("sample_quara_constrictor", 1),
                ]
            ],
        },
    }
    for name, document in outputs.items():
        path = ROOT / "content/quests" / name
        serialized = json.dumps(document, indent=2) + "\n"
        if args.check:
            if not path.exists() or path.read_text() != serialized:
                raise SystemExit(f"stale generated callback shard {path}")
        else:
            path.write_text(serialized)


if __name__ == "__main__":
    main()
