"""Generate the chosen Podzilla journey from the pinned recipe and retained placements."""
import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
import world_region_codec as codec

QUEST = "oteryn:quest.authored.podzilla_quest"
PREFIX = "oteryn:quest-progress/podzilla/"
TRACK = PREFIX + "journey"
RECIPE = "content/quests/definitions/quests-00300-00351.json"
WIKI = "https://www.tibiawiki.com.br/index.php?oldid=445577"
SPOILER = "https://tibia.fandom.com/index.php?curid=106903&oldid=1106090"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
PLACEMENTS = ROOT / "content/world/placements"


def pos(cell):
    x, y, z = cell
    return dict(x=x, y=y, floor=-z)


def guard(start, end=None, track=TRACK, **extra):
    return dict(track=track, minimum=start, maximum=start, set=start if end is None else end, **extra)


def counter(name, maximum):
    return dict(key=PREFIX + name, initial=0, minimum=0, maximum=maximum)


def item(item_id):
    return f"oteryn:item.tibia.i{item_id}"


def creature(name):
    return "oteryn:creature." + name


def stage(name, kind, complete=False, **data):
    return dict(key=name, completes=complete, trigger=dict(kind=kind, **data))


def reward(name, npc, words, storage, reply, *, source=None, take=None, give=None,
           outfit=None, carried=None, complete=False):
    callback = dict(
        key="oteryn:quest-reward/podzilla/" + name, quest=QUEST,
        npc="oteryn:npc." + npc, keywords=words, topic=0,
        next_topic=0, storage=storage, take=take or [],
        give=dict(item=item(give), count=1) if give else None,
        outfit=dict(outfit=outfit, addons=0) if outfit else None, achievement=None,
        reply=[reply], sources=[WIKI, source or SPOILER],
    )
    if carried:
        callback["carried_item"] = item(carried)
    return stage(name, "carried_use" if carried else "npc_dialogue", complete, callback=callback)


def kill(name, actor, gate, goal, area, advance=None, encounter=None):
    low, high = area
    data = dict(
        key="oteryn:quest-transition/native-kills/podzilla-" + name, creature=creature(actor),
        gate=TRACK, gate_value=gate, track=PREFIX + name, maximum=goal,
        death_area=dict(minimum=low, maximum=high),
    )
    if advance is not None:
        data["advance_gate_to"] = advance
    if encounter:
        data["encounter_source"] = "oteryn:quest-callback/podzilla/" + encounter
    return stage(name, "kill", counter=data)


def documents():
    from functools import cache

    palette = json.loads((PLACEMENTS / "index.json").read_text())["palette"]
    regions = set()

    records = json.loads((ROOT / RECIPE).read_text())["records"]
    index, record = next((i, row["definition"]) for i, row in enumerate(records)
                         if row["definition"]["identity"]["key"] == QUEST)
    recipe = json.dumps(record["recipe"], sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    recipe_digest = hashlib.sha256(recipe.encode()).hexdigest()
    canonical = f"canonical:{RECIPE}:1#/records/{index}/definition/recipe:sha256:{recipe_digest}"

    @cache
    def tiles(region):
        return {(x, y): [palette[i] for i, depth, _ in items if depth == 0]
                for _, sector in codec.decode_region((PLACEMENTS / region).read_bytes())[3]
                for x, y, _, _, _, items in sector}

    def stack(cell):
        x, y, z = cell
        region = codec.region_name(z, x // 256, y // 256)
        regions.add(f"content/world/placements/{region}")
        return tiles(region)[x, y]

    def callback(name, coord, appearance, storage, *, tool=None, reusable=False,
                 arrival=None, effects=None, message=None):
        matches = [n for n, row in enumerate(stack(coord))
                   if row.get("source_item_id") == appearance and not row["provisional"]]
        if len(matches) != 1:
            raise ValueError(f"{name}: expected an admitted occurrence of {appearance} at {coord}")
        at = pos(coord)
        result = dict(
            key="oteryn:quest-callback/podzilla/" + name, quest=QUEST, trigger="use",
            selector=dict(position=at, appearance=appearance, action=None, unique=None,
                          native=dict(position=at, appearance=appearance, ordinal=matches[0])),
            lever=None, reversible=False, passages=[], storage=storage,
            teleport=pos(arrival) if arrival else None,
            offerings=[], return_on_failure=False, failure_message=None,
            sources=[WIKI, SPOILER, canonical],
        )
        if arrival:
            stack(arrival)
        if any(not row.get("read_only", False) for row in storage):
            result["requires_world_admission"] = True
        if tool:
            result["item_on_target"] = dict(item=item(tool), count=1, replacement=None,
                                            target_replacement=None, reusable=reusable,
                                            selected_instance=True)
        if effects:
            result["effects"] = effects
        if message:
            result["success_message"] = message
        return result

    def use(name, *args, **kwargs):
        return stage(name, "map_use", callback=callback(name, *args, **kwargs))

    def encounter(name, phase, source, appearance, staging, arrival, monsters, bounds):
        for cell in [staging, arrival, *bounds, *(at for _, at in monsters)]:
            stack(cell)
        config = dict(
            minimum_level=300, phase="podzilla_" + phase,
            players=[dict(**{"from": pos(staging), "to": pos(arrival)})],
            monsters=[dict(creature=creature(actor), position=pos(at)) for actor, at in monsters],
            room_min=pos(bounds[0]), room_max=pos(bounds[1]),
        )
        return use(name, source, appearance, [], effects=dict(encounter=config))

    def visual(name, cell, appearance, message):
        return callback(name, cell, appearance, [], message=message,
                        effects=dict(magic=dict(position=pos(cell), effect=13)))

    root_bounds = ((33843, 32061, 8), (33850, 32064, 8))
    root_actors = [
        ("rootthing_nutshell", (x, y, 8))
        for x, y in [(33846, 32061), (33847, 32061), (33848, 32061),
                     (33843, 32062), (33844, 32062), (33845, 32062), (33846, 32062),
                     (33847, 32062), (33848, 32062), (33849, 32062),
                     (33845, 32063), (33846, 32063), (33847, 32063)]
    ]
    coin_bounds = ((33844, 31989, 10), (33850, 31997, 10))
    boss_bounds = ((33847, 31983, 11), (33853, 31986, 11))
    levels = [
        reward("expedition", "gunther", ["stopped"], [guard(0, 1)],
               "Captain Seahorse is expecting you.", source=CRYSTAL + "npc/gunther.lua:65-74"),
        reward("passage", "captain_seahorse", ["gunther"], [guard(1, 2)],
               "Use the deck planks beside me to board the expedition."),
        use("landfall", (33175, 31764, 6), 408, [guard(2, 3)], arrival=(33832, 32014, 7)),
        reward("clues", "atui", ["help"], [guard(3, 4)], "Eat the Demon Root to understand the plant people.",
               give=48510),
        reward("demon-root", "atui", [], [guard(4, 5)], "You can now understand the plant people.",
               take=[dict(item=item(48510), count=1)], carried=48510),
        reward("blossom", "two_lips", ["worth", "help"], [guard(5, 6)],
               "Defeat the root guards, then cut the exposed roots with this sickle.",
               give=48413, source=CRYSTAL + "npc/two_lips.lua:54-65"),
        encounter("roots-entry", "roots", (33848, 32060, 8), 4579,
                  (33847, 32060, 8), (33848, 32063, 8), root_actors, root_bounds),
        use("cut-roots", (33850, 32061, 8), 10856,
            [guard(6, preserve=True), dict(track=PREFIX + "cuts", minimum=0, maximum=9, set=1, increment=True)],
            tool=48413, reusable=True, message="You cut the exposed root."),
        reward("bloom", "two_lips", ["worth"],
               [guard(6, 7), guard(10, track=PREFIX + "cuts", preserve=True)],
               "Use the garden forcefield and protect the Bloom from the beetles."),
        use("bloom-entry", (33836, 31982, 6), 34111, [guard(7, 8)], arrival=(33838, 31989, 6)),
        kill("bloom-defense", "herd_weevil", 8, 100, ((33790, 31955, 6), (33920, 32100, 6))),
        reward("report-bloom", "two_lips", ["report"],
               [guard(8, 9), guard(100, track=PREFIX + "bloom-defense", preserve=True)],
               "The Bloom is safe! Use dew to soothe the burning Plant Heart, then report back to me."),
        use("soothe-heart", (33881, 31981, 9), 45317,
            [guard(9, preserve=True),
             dict(track=PREFIX + "dew", minimum=0, maximum=98, set=1, increment=True)],
            message="The dew soothed the burning heart."),
        reward("report-heart", "two_lips", ["report"],
               [guard(9, preserve=True), guard(99, track=PREFIX + "dew", preserve=True),
                guard(0, 1, track=PREFIX + "heart-reported")],
               "The fire is out! Offer Sprout Sentinel your help."),
        reward("sprout", "sprout_sentinel", ["help"],
               [guard(9, 10), guard(99, track=PREFIX + "dew", preserve=True),
                guard(1, track=PREFIX + "heart-reported", preserve=True)],
               "Protect the sprouts from the Rootthing Bug Trackers. Then report back to me.",
               source=CRYSTAL + "npc/sprout_sentinel.lua:53-63"),
        kill("sprout-defense", "rootthing_bug_tracker", 10, 100,
             ((33790, 31955, 9), (33920, 32100, 9))),
        reward("report-sprout", "sprout_sentinel", ["report"],
               [guard(10, 11), guard(100, track=PREFIX + "sprout-defense", preserve=True)],
               "The sprouts are safe, but the Crimson Death Blossom has spread Rootthing Cocoons. Destroy twenty and report back."),
        kill("cocoons", "rootthing_cocoon", 11, 20,
             ((33790, 31955, 8), (33920, 32100, 9))),
        reward("report-symbiosis", "sprout_sentinel", ["report"],
               [guard(11, 12), guard(20, track=PREFIX + "cocoons", preserve=True)],
               "Now break through Doctor Marrow's barrier and use a gold coin on the generator."),
        encounter("coin-toss-entry", "coin_toss", (33848, 31986, 10), 34111,
                  (33847, 31987, 10), (33847, 31990, 10),
                  [("quara_looter", (33846, 31992, 10))], coin_bounds),
        use("coin-toss", (33848, 31994, 10), 33017, [guard(12, 13)], tool=3031,
            message="The generator fails. The passage below is open."),
        use("descent", (33849, 31998, 10), 469, [guard(13, read_only=True)],
            arrival=(33854, 31983, 11)),
        encounter("rootkraken-entry", "rootkraken", (33855, 31984, 11), 34111,
                  (33854, 31983, 11), (33853, 31983, 11),
                  [("the_rootkraken", (33850, 31983, 11)), ("doctor_marrow", (33850, 31986, 11)),
                   ("quara_raider", (33852, 31985, 11))], boss_bounds),
        use("final-generator", (33848, 31983, 11), 8280,
            [dict(track=PREFIX + "generator", minimum=0, maximum=1, set=1)],
            tool=3031, message="The shields around Rootkraken and Doctor Marrow collapse."),
        kill("rootkraken", "the_rootkraken", 13, 1, boss_bounds, 14, "rootkraken-entry"),
        use("return-to-two-lips", (33855, 31983, 11), 8279, [guard(14, read_only=True)],
            arrival=(33807, 31981, 6)),
        reward("leader", "two_lips", ["leader"], [guard(14, 15)],
               "<Leader defeated! We save! Receive garment as reward!>",
               outfit="oteryn:outfit.rootwalker", give=46628, complete=True),
    ]
    world = [
        visual("weakened-barrier", (33844, 31993, 10), 10857, "The overload clears the weakened barrier."),
        visual("vortex", (33853, 31985, 11), 8287, "Vortex energy surrounds you for 45 seconds."),
        visual("barrier-west", (33851, 31983, 11), 8280, "Your energy destroys the first barrier."),
        visual("barrier-east", (33852, 31983, 11), 8287, "Your energy destroys the second barrier."),
    ]
    bindings = dict(schema=1, quests=[dict(
        quest=QUEST, recipe_sha256=recipe_digest,
        sources=[RECIPE, WIKI, SPOILER, *sorted(regions)], admission=dict(minimum_level=300, premium=True),
        tracks=[counter(name, maximum) for name, maximum in
                [("journey", 15), ("cuts", 10), ("bloom-defense", 100), ("dew", 99), ("heart-reported", 1),
                 ("sprout-defense", 100), ("cocoons", 20), ("generator", 1), ("rootkraken", 1)]],
        stages=levels,
    )])
    return {
        "content/quests/authored-bindings/podzilla.json": bindings,
        "content/quests/world-callbacks/podzilla-room-actions.json": dict(schema=1, callbacks=world),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for filename, document in documents().items():
        path = ROOT / filename
        expected = json.dumps(document, ensure_ascii=False, indent=2) + "\n"
        if args.check:
            if path.read_text() != expected:
                raise SystemExit(f"{filename} is stale")
        else:
            path.write_text(expected)
