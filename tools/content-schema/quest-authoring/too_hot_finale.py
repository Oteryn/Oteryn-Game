"""Lower the retained Brainstealer layout and Wiki finale into native callbacks."""
import argparse
import hashlib
import json
from pathlib import Path

from questpc_native_anchors import NativeAnchors

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.too_hot_to_handle_quest"
STAGE = "oteryn:quest-progress/too-hot/stage"
SHIELD = "oteryn:quest-progress/too-hot/crystal-shield"
CLEAR = "oteryn:quest-progress/too-hot/brainstealer-clear"
NPC = "oteryn:npc.gnomevisor"
WIKI = "https://www.tibiawiki.com.br/index.php?curid=51796&oldid=424113"
SPOILER = "https://tibia.fandom.com/wiki/Too_Hot_to_Handle_Quest/Spoiler?oldid=1107109"
DONOR = ("crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
         "data-global/scripts/actions/bosses_levers/the_brainstealer.lua:1-23")


def pos(point):
    x, y, floor = point
    return dict(x=x, y=y, floor=-floor)


def storage(track, minimum, maximum, **fields):
    return dict(track=track, minimum=minimum, maximum=maximum, **fields)


def world(key, trigger, point, ordinal, appearance, **fields):
    at = pos(point)
    return dict(key="oteryn:quest-callback/too-hot/" + key, quest=QUEST, trigger=trigger,
                selector=dict(position=at, appearance=appearance,
                              ordinal=ordinal if trigger == "use" else None, native=dict(position=at, appearance=appearance, ordinal=ordinal)),
                lever=None, reversible=False, passages=[], offerings=[], return_on_failure=False,
                storage=[storage(SHIELD, 6, 7, set=6, read_only=True)],
                sources=[DONOR, WIKI], **fields)


def npc(key, name, keyword, change, required, reply, **fields):
    return dict(key="oteryn:quest-reward/too-hot-" + key, quest=QUEST, npc=name,
                keywords=[keyword], topic=fields.get("topic", 0), next_topic=fields.get("next_topic", 0),
                storage=change, requires=required,
                take=[], give=fields.get("give"), outfit=None, achievement=fields.get("achievement"),
                completes=fields.get("completes", False),
                reply=[reply], sources=fields.get("sources", [WIKI]))


def documents():
    catalogue = json.loads((ROOT / "content/encounters/bosses/crystal-lever-candidates.json").read_text())
    layout, = [row for row in catalogue["records"] if row["boss_name"] == "The Brainstealer"]
    if layout["sha256"] != "f1b75c267fc976cdc528d577a32ec766a6a9dab47f3a6040e56cdd38ea0d7c1f":
        raise ValueError("Brainstealer donor layout changed")
    anchors = NativeAnchors(ROOT)
    lever, access = (32529, 31122, 15), (32054, 31461, 15)
    anchors.require(pos(lever), [429, 2342, 8911])
    anchors.require(pos(access), [7066, 37001])
    anchors.validate(pos((32660, 31826, 10)), 103)
    ward_tiles = [(32494, 31124, 15), (32503, 31124, 15)]
    add_tiles = [(32495, 31123, 15), (32502, 31123, 15)]
    for point, ground in zip(ward_tiles + add_tiles, [36278, 36279, 36278, 36280], strict=True):
        anchors.validate(pos(point), ground)
    phase = dict(
        thresholds=[50, 25], wards=list(map(pos, ward_tiles)), add_spawns=list(map(pos, add_tiles)),
        # The native roster has neither finale summon; use an immobile ward visual and
        # the donor's admitted parasite AI to carry the two exact wave roles.
        ward_creature="oteryn:creature.a_shielded_astral_glyph",
        add_creature="oteryn:creature.brain_parasite",
        hits_per_ward=70, reflection_range=1,
        time_limit_ms=layout["time_limit_seconds"] * 1000,
        victory_exit_ms=layout["after_kill_seconds"] * 1000, exit=pos(layout["exit_position"]),
        # BR documents 7.5%/5s death ticks in the neighboring Warzones. Round
        # down for the finale and use the native drowning countdown's five ticks.
        curse_interval_ms=5000, curse_damage_percent=7, curse_ticks=5,
    )
    encounter = dict(
        minimum_level=layout["minimum_level"],
        players=[{"from": pos(a), "to": pos(b)} for a, b in
                 zip(layout["lever_positions"], layout["entry_positions"], strict=True)],
        monsters=[dict(position=pos(layout["boss_position"]), creature=layout["creature_key"])],
        room_min=pos(layout["zone_from"]), room_max=pos(layout["zone_to"]),
        phase=dict(ward_waves=phase),
    )
    # The retained entrance teleports just beyond the five staging stations.
    world_doc = dict(schema=1, callbacks=[
        world("brainstealer-access", "step_in", access, 1, 37001,
              teleport=pos((32537, 31122, 15)), effects=dict(scripted_teleport=True)),
        world("brainstealer-lever", "use", lever, 2, 8911, teleport=None,
              effects=dict(encounter=encounter)),
    ])
    world_doc["callbacks"][0].update(return_on_failure=True, failure_message="You need a level 6 crystal shield.")
    # Every party member crosses the shield gate before reaching the isolated lever.
    world_doc["callbacks"][1]["storage"] = []
    # Cursed Crypt, mapper 127.91 / 124.101 / 9. Only the approach is located;
    # the map does not establish a destination for the Diremaw room.
    crack = (32603, 31845, 9)
    anchors.require(pos(crack), [409])
    discovery = world("crypt-crack", "step_in", crack, 0, 409, teleport=None,
                      requires_world_admission=True)
    shard = "content/quests/definitions/quests-00200-00299.json"
    records = json.loads((ROOT / shard).read_text())["records"]
    (index, definition), = [(i, row["definition"]) for i, row in enumerate(records)
                            if row["definition"]["identity"]["key"] == QUEST]
    raw = json.dumps(definition, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    digest = hashlib.sha256(raw.encode()).hexdigest()
    discovery.update(storage=[storage(STAGE, 3, 3, set=4)],
                     sources=[f"canonical:{shard}:1#/records/{index}/definition:sha256:{digest}",
                              SPOILER + "#Cursed_Crypt",
                              "content/world/placements/region-z09-x127-y124.b3"])
    world_doc["callbacks"].append(discovery)
    investigator = "oteryn:npc.gnomystery"
    npc_doc = dict(schema=1, tracks=[
        dict(writable=True, key=SHIELD, quest=QUEST, initial=0, min=0, max=7, sources=[WIKI]),
    ], callbacks=[
        npc("brainstealer-shield", NPC, "expecting", [storage(SHIELD, 0, 0, set=6)],
            [storage(STAGE, 5, 5)], "Your work in the crypt is complete. Take this shield into the depths.",
            sources=[WIKI, SPOILER + "#Cursed_Crypt"]),
        npc("brainstealer-hand-in", NPC, "doing", [storage(STAGE, 5, 5, set=6)],
            [storage(CLEAR, 1, 1), storage(SHIELD, 6, 6)],
            "You silenced the Brainstealer. Take this casket. Ask me about your shield when you are ready for the final upgrade.",
            give=dict(item="oteryn:item.tibia.i36836", count=1),
            achievement="oteryn:achievement/some_like_it_hot", completes=True,
            sources=[WIKI, SPOILER + "#The_Brainstealer"]),
        npc("brainstealer-upgrade", NPC, "shield", [storage(SHIELD, 6, 6, set=7)],
            [storage(STAGE, 6, 6)], "Your crystal shield is now at level seven.",
            sources=[SPOILER + "#Shield_Level_7", SPOILER + "#Transcripts"]),
        npc("crypt-news", investigator, "news", [storage(STAGE, 4, 4, set=5)], [],
            "So we were right. There is an entrance! We will send out people to get more knowledge about this place immediately.",
            topic=1, sources=[SPOILER + "#Transcripts"]),
        npc("crypt-talk", investigator, "talk", [storage(STAGE, 4, 4, set=4, preserve=True)], [],
            "Do you have any news for me?", next_topic=1, sources=[SPOILER + "#Transcripts"]),
    ])
    npc_doc["callbacks"].sort(key=lambda callback: callback["key"])
    x1, y1, z = layout["zone_from"]
    x2, y2, _ = layout["zone_to"]
    death_doc = dict(schema=1, quest=QUEST, runtime_enabled=True,
                     tracks=[dict(key=CLEAR, initial=0, min=0, max=1)],
                     rules=[dict(creature=layout["creature_key"], define_transition=True,
                                 effects=[dict(track=CLEAR, default=0, set=1,
                                               **{"from": dict(kind="eq", value=0)})],
                                 room=[x1, y1, x2, y2, -z], sources=[WIKI],
                                 transition="oteryn:quest-transition/too-hot/brainstealer-defeated")])
    return {"world-callbacks": world_doc, "npc-callbacks": npc_doc, "native-death-bindings": death_doc}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for family, document in documents().items():
        path = ROOT / "content/quests" / family / "too-hot-finale.json"
        rendered = json.dumps(document, indent=2) + "\n"
        if args.check:
            if path.read_text() != rendered:
                raise ValueError(f"stale {path}")
        else:
            path.write_text(rendered)
