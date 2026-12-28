"""Generate M01c's source-pinned native entry bindings."""

import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = Path("content/quests/authored-bindings/qmech-m01c-dead-archer.json")
QUEST = "oteryn:quest.dead_archer_quest"
TRACK = "oteryn:quest-progress/m01c-dead-archer-route"
ENTRANCE = (32493, 32259, 7)
WIKI = "https://www.tibiawiki.com.br/index.php?curid=53187&oldid=433964"
BODY_SHA = "baa2bccd9eb87e55245e538350a84a44db3c2696bb567ff5117d3d8dd25a5b06"


def chosen(
    root=ROOT,
    quest=QUEST,
    expected=("s1", "use", 1, ["Shovel", "Thais troll cave"]),
    minimum_level=0,
    premium=False,
    prerequisites=(),
):
    matches = []
    for path in sorted((root / "content/quests/definitions").glob("quests-*.json")):
        for record in json.loads(path.read_bytes())["records"]:
            definition = record["definition"]
            if definition["identity"]["key"] == quest:
                matches.append((path.relative_to(root).as_posix(), definition))
    if len(matches) != 1:
        raise ValueError("M01C_DEAD_ARCHER_IDENTITY")
    path, definition = matches[0]
    selected = definition["oteryn_recipe"]
    if (
        selected["profile"] != "chosen_source_completion_v1"
        or not selected["chosen_data_complete"]
    ):
        raise ValueError("M01C_DEAD_ARCHER_CHOSEN_RECIPE")
    recipe = selected["payload"]["recipe"]
    req = recipe["requirements"]
    first = recipe["stages"][0]
    if (req["min_level"], req["premium"], req["prerequisites"]) != (
        minimum_level,
        premium,
        list(prerequisites),
    ):
        raise ValueError("M01C_DEAD_ARCHER_ACTOR_ADMISSION")
    if (first["key"], first["kind"], first["count"], first["targets"]) != expected:
        raise ValueError("M01C_DEAD_ARCHER_FIRST_STEP")
    return path, recipe


def build(root=ROOT):
    path, recipe = chosen(root)
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    # Map format: x<<32 | y<<16 | Tibia depth<<8 | top-level ordinal; ground=0.
    x, y, depth = ENTRANCE
    key = (x << 32) | (y << 16) | (depth << 8)
    openings = {}
    for record in json.loads((root / "content/craft/recipes.json").read_bytes())[
        "records"
    ]:
        conversion = record["recipe"]
        if conversion.get("tool") != "shovel":
            continue
        used = conversion["input_item"]
        if used["key"] not in ("oteryn:item.tibia.i3457", "oteryn:item.tibia.i5710"):
            continue
        result = int(conversion["opened_target"]["key"].rsplit("i", 1)[1])
        openings.setdefault(result, []).append(
            {"key": used["key"], "revision": used["revision"]}
        )
    if set(openings) != {594, 607, 609, 868}:
        raise ValueError("M01C_DEAD_ARCHER_PINNED_SHOVEL_RESULTS")
    stages = []
    for result, tools in sorted(openings.items()):
        stages.append(
            {
                "key": f"s1-shovel-{result}",
                "completes": False,
                "trigger": {
                    "kind": "terrain_use",
                    "usage": {
                        "key": f"oteryn:quest-terrain-use/m01c-dead-archer-{result}",
                        "tools": sorted(tools, key=lambda tool: tool["key"]),
                        "placement_key": key,
                        "result": result,
                        "storage": [
                            {
                                "track": TRACK,
                                "minimum": 0,
                                "maximum": 0,
                                "set": 1,
                                "preserve": False,
                            }
                        ],
                        "sources": [
                            WIKI,
                            f"wikitext-sha256:{BODY_SHA}",
                            "content/craft/recipes.json:shovel openings",
                        ],
                    },
                },
            }
        )
    return {
        "schema": 1,
        "quests": [
            {
                "quest": QUEST,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "tracks": [{"key": TRACK, "initial": 0, "minimum": 0, "maximum": 3}],
                "stages": stages,
                "sources": [
                    path + ":s1",
                    WIKI,
                    "docs/reference/content-prep/questpc3-m01c/dead-archer-sources.md",
                ],
            }
        ],
    }


def collection_entry(root, quest, targets, item, number, slug, minimum_level=0):
    path, recipe = chosen(root, quest, ("s1", "collect", 1, targets), minimum_level)
    source_path = (
        root / "tools/content-schema/quest-authoring/samples/chests/claims.json"
    )
    claims = json.loads(source_path.read_bytes())

    # All accepted donor claims for this number must agree on the physical key.
    def rewards(value):
        if isinstance(value, dict):
            if value.get("key_binding") == f"canary:door-key/{number}":
                yield value
            for child in value.values():
                yield from rewards(child)
        elif isinstance(value, list):
            for child in value:
                yield from rewards(child)

    matches = list(rewards(claims))
    if not matches or any(
        [(r["item"]["key"], r["count"]) for r in reward["items"]]
        != [(f"canary:item/{item}", 1)]
        for reward in matches
    ):
        raise ValueError("M01C_COLLECTION_KEY_SOURCE")
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    track = f"oteryn:quest-progress/m01c-{slug}-route"
    evidence = f"tools/content-schema/quest-authoring/samples/chests/claims.json:key_binding=canary:door-key/{number}"
    native = {
        "quest": quest,
        "recipe_sha256": hashlib.sha256(raw).hexdigest(),
        "tracks": [
            {"key": track, "initial": 0, "minimum": 0, "maximum": len(recipe["stages"])}
        ],
        "stages": [
            {
                "key": f"s1-key-{number}",
                "completes": False,
                "trigger": {
                    "kind": "collect",
                    "collection": {
                        "key": f"oteryn:quest-collection/m01c-{slug}-key",
                        "items": [
                            {
                                "item": f"oteryn:item.tibia.i{item}",
                                "count": 1,
                                "key_number": number,
                            }
                        ],
                        "storage": [
                            {"track": track, "minimum": 0, "maximum": 0, "set": 1}
                        ],
                        "sources": [evidence],
                    },
                },
            }
        ],
        "sources": [path + ":s1", evidence],
    }
    if minimum_level:
        native["admission"] = {"minimum_level": minimum_level}
    return {"schema": 1, "quests": [native]}


def build_fanfare(root=ROOT):
    return collection_entry(
        root,
        "oteryn:quest.fanfare_quest",
        ["Key 3520", "Carlin boat-side box"],
        2973,
        3520,
        "fanfare",
    )


def build_black_knight(root=ROOT):
    document = collection_entry(
        root, "oteryn:quest.black_knight_quest", ["Key 5010", "dead trees"],
        2969, 5010, "black-knight", 50,
    )
    quest = document['quests'][0]
    position = (32824, 31969, 8)
    capture_path = 'tools/content-schema/world-authoring/samples/m01c-key-doors.json'
    doors = json.loads((root / capture_path).read_bytes())['bindings']
    if not any(tuple(row['position']) == position and row['key_number'] == 5010 for row in doors):
        raise ValueError('Black Knight Villa key door capture changed')
    placement, source = native_numbered_door(root, position, 6248, 5010)
    quest['stages'].append({'key': 's2-villa-entry', 'completes': False,
        'trigger': {'kind': 'door_use', 'usage': {
            'key': 'oteryn:quest-door-use/m01c-black-knight-villa',
            'native_placement_key': placement, 'key_number': 5010,
            'storage': [{'track': quest['tracks'][0]['key'], 'minimum': 1, 'maximum': 1, 'set': 2}],
            'sources': ['https://tibia.fandom.com/index.php?curid=5609&oldid=855038',
                        capture_path + ':key5010', source]}}})
    return document


def native_numbered_door(root, position, appearance, number):
    sys.path.insert(0, str(root / 'tools/content-schema/world-authoring'))
    import world_region_codec as codec

    x, y, z = position
    region = f'content/world/placements/region-z{z:02d}-x{x // 256:03d}-y{y // 256:03d}.b3'
    palette = json.loads((root / 'content/world/placements/index.json').read_bytes())['palette']
    matches = [
        ordinal for _, tiles in codec.decode_region((root / region).read_bytes())[3]
        for tx, ty, _, house, _, items in tiles if (tx, ty) == (x, y) and not house
        for ordinal, (index, _, attrs) in enumerate(item for item in items if not item[1])
        if palette[index]['source_item_id'] == appearance and (attrs or {}).get('action') == number
    ]
    if len(matches) != 1:
        raise ValueError(f'Expected one native key {number} door at {position}')
    return (x << 32) | (y << 16) | (z << 8) | matches[0], region + f':{x},{y},{z}'



def build_grimvale(root=ROOT):
    quest = "oteryn:quest.grimvale_quest"
    path, recipe = chosen(
        root, quest, ("s1", "collect", 5, ["Purple Nightshade Blossom"]), premium=True
    )
    items_path = Path("content/items/definitions/items-11000-11499.json")
    matches = [
        r["definition"]
        for r in json.loads((root / items_path).read_bytes())["records"]
        if r["definition"]["identity"]["key"] == "oteryn:item.tibia.i22082"
    ]
    if (
        len(matches) != 1
        or matches[0]["semantics"]["presentation"]["value"]["name"]["value"]
        != "purple nightshade blossoms"
    ):
        raise ValueError("M01C_GRIMVALE_HARVESTED_ITEM")
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    track = "oteryn:quest-progress/m01c-grimvale-route"
    evidence = [
        "content/items/definitions/items-11000-11499.json:oteryn:item.tibia.i22082",
        "imports/canary/items-xml/items.xml:43886",
    ]
    document = {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "admission": {"minimum_level": 0, "premium": True},
                "tracks": [
                    {
                        "key": track,
                        "initial": 0,
                        "minimum": 0,
                        "maximum": len(recipe["stages"]),
                    }
                ],
                "stages": [
                    {
                        "key": "s1-blossoms",
                        "completes": False,
                        "trigger": {
                            "kind": "collect",
                            "collection": {
                                "key": "oteryn:quest-collection/m01c-grimvale-blossoms",
                                "items": [
                                    {"item": "oteryn:item.tibia.i22082", "count": 5}
                                ],
                                "storage": [
                                    {
                                        "track": track,
                                        "minimum": 0,
                                        "maximum": 0,
                                        "set": 1,
                                    }
                                ],
                                "sources": evidence,
                            },
                        },
                    }
                ],
                "sources": [path + ":s1", *evidence],
            }
        ],
    }

    hunt = recipe["stages"][1]
    if (hunt["key"], hunt["kind"], hunt["count"], hunt["targets"]) != (
        "s2",
        "kill",
        10,
        ["Werewolf", "Werebear", "Wereboar"],
    ):
        raise ValueError("M01C_GRIMVALE_HUNT_STAGE")
    wanted = {
        "Werewolf": "oteryn:creature.werewolf",
        "Werebear": "oteryn:creature.werebear",
        "Wereboar": "oteryn:creature.wereboar",
    }
    found = {}
    for source in sorted(
        (root / "content/creatures/definitions").glob("creatures-*.json")
    ):
        for record in json.loads(source.read_bytes())["records"]:
            name = (
                record.get("authoring", {})
                .get("profile", {})
                .get("details", {})
                .get("display_name")
            )
            if name in wanted:
                if (
                    name in found
                    or record["definition"]["identity"]["key"] != wanted[name]
                ):
                    raise ValueError("M01C_GRIMVALE_CREATURE_IDENTITY")
                found[name] = record["definition"]["identity"]["key"]
    if found != wanted:
        raise ValueError("M01C_GRIMVALE_CREATURE_SET")
    native = document["quests"][0]
    kills = "oteryn:quest-progress/m01c-grimvale-kills"
    native["tracks"].append({"key": kills, "initial": 0, "minimum": 0, "maximum": 10})
    for name, creature in sorted(found.items()):
        native["stages"].append(
            {
                "key": "s2-" + name.lower(),
                "completes": False,
                "trigger": {
                    "kind": "kill",
                    "counter": {
                        "key": "oteryn:quest-transition/native-kills/m01c-grimvale-"
                        + name.lower(),
                        "creature": creature,
                        "track": kills,
                        "gate": track,
                        "gate_value": 1,
                        "minimum": 0,
                        "maximum": 10,
                        "advance_gate_to": 2,
                    },
                },
            }
        )
    native["sources"].extend(
        [
            path + ":s2",
            "content/creatures/definitions/creatures-01500-01863.json:Werewolf/Werebear/Wereboar",
        ]
    )
    return document


def build_decaying_defender(root=ROOT):
    quest = "oteryn:quest.decaying_defender_outfits_quest"
    requirement = "Rotten Blood journey"
    path, recipe = chosen(
        root,
        quest,
        ("s1", "kill", 1, ["Bakragore"]),
        minimum_level=250,
        premium=True,
        prerequisites=[requirement],
    )
    matches = []
    for source in sorted(
        (root / "content/creatures/definitions").glob("creatures-*.json")
    ):
        for record in json.loads(source.read_bytes())["records"]:
            if (
                record.get("authoring", {})
                .get("profile", {})
                .get("details", {})
                .get("display_name")
                == "Bakragore"
            ):
                matches.append(
                    (
                        source.relative_to(root).as_posix(),
                        record["definition"]["identity"]["key"],
                    )
                )
    if matches != [
        (
            "content/creatures/definitions/creatures-00000-00499.json",
            "oteryn:creature.bakragore",
        )
    ]:
        raise ValueError("M01C_DECAYING_DEFENDER_NATIVE_BOSS")
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    route = "oteryn:quest-progress/m01c-decaying-defender-route"
    kills = "oteryn:quest-progress/m01c-decaying-defender-kills"
    return {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "admission": {
                    "minimum_level": 250,
                    "premium": True,
                    "prerequisites": [
                        {
                            "requirement": requirement,
                            "quest": "oteryn:quest/rotten-blood",
                        }
                    ],
                },
                "tracks": [
                    {
                        "key": route,
                        "initial": 0,
                        "minimum": 0,
                        "maximum": len(recipe["stages"]),
                    },
                    {"key": kills, "initial": 0, "minimum": 0, "maximum": 1},
                ],
                "stages": [
                    {
                        "key": "s1-bakragore",
                        "completes": False,
                        "trigger": {
                            "kind": "kill",
                            "counter": {
                                "key": "oteryn:quest-transition/native-kills/m01c-decaying-defender-bakragore",
                                "creature": matches[0][1],
                                "track": kills,
                                "gate": route,
                                "gate_value": 0,
                                "minimum": 0,
                                "maximum": 1,
                                "advance_gate_to": 1,
                            },
                        },
                    }
                ],
                "sources": [
                    path + ":s1",
                    matches[0][0] + ":Bakragore",
                    "crates/gameplay/quests/src/quest/rotten_blood.rs:QUEST",
                    "crates/gameplay/durability/src/durability/quest_state/native_prerequisites.rs:completed",
                ],
            }
        ],
    }


def build_illuminator(root=ROOT):
    quest = "oteryn:quest.illuminator_outfits_quest"
    requirement = "Between the Lines Quest"
    parent = "oteryn:quest.between_the_lines_quest"
    path, recipe = chosen(
        root,
        quest,
        ("s1", "collect", 1, ["Scallop Shell"]),
        minimum_level=200,
        premium=True,
        prerequisites=[requirement],
    )
    parents = [
        p.relative_to(root).as_posix()
        for p in sorted((root / "content/quests/definitions").glob("quests-*.json"))
        for r in json.loads(p.read_bytes())["records"]
        if r["definition"]["identity"]["key"] == parent
    ]
    if len(parents) != 1:
        raise ValueError("M01C_ILLUMINATOR_PARENT_IDENTITY")
    shell = "oteryn:item.tibia.i51656"
    horn = "oteryn:item.tibia.i51657"
    expected = {shell: "scallop shell", horn: "sand-filled horn"}
    items = {}
    for shard in sorted((root / "content/items/definitions").glob("items-*.json")):
        for row in json.loads(shard.read_bytes())["records"]:
            definition = row["definition"]
            key = definition["identity"]["key"]
            if key in expected:
                name = definition["semantics"]["presentation"]["value"]["name"]["value"]
                if key in items or name != expected[key]:
                    raise ValueError("M01C_ILLUMINATOR_ITEM_IDENTITY")
                items[key] = shard.relative_to(root).as_posix() + ":" + key
    if items.keys() != expected.keys():
        raise ValueError("M01C_ILLUMINATOR_MISSING_ITEM")
    steps = recipe["stages"]
    if len(steps) != 5 or steps[-1]["kind"] != "complete":
        raise ValueError("M01C_ILLUMINATOR_STAGES")
    for index, item in enumerate((shell, shell, horn, horn)):
        step = steps[index]
        if (step["key"] != f"s{index + 1}" or step["count"] != 1
                or step["kind"] != ("use" if index % 2 else "collect")
                or step["target_items"][0]["item"]["key"] != item):
            raise ValueError("M01C_ILLUMINATOR_STEP")
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    track = "oteryn:quest-progress/m01c-illuminator-route"
    evidence = [path + ":s1", items[shell], parents[0] + ":" + parent]
    wiki = "https://tibia.fandom.com/index.php?curid=109156&oldid=1119531"
    crystal = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data/scripts/actions/items/usable_outfit_items.lua"
    outfit = "oteryn:outfit.illuminator"

    def storage(before, after):
        return [{"track": track, "minimum": before, "maximum": before, "set": after}]

    def collect(stage, slug, item, sources):
        return {
            "key": f"s{stage}-{slug}",
            "completes": False,
            "trigger": {
                "kind": "collect",
                "collection": {
                    "key": f"oteryn:quest-collection/m01c-illuminator-{slug}",
                    "items": [{"item": item, "count": 1}],
                    "storage": storage(stage - 1, stage),
                    "sources": sources,
                },
            },
        }

    def use(stage, slug, item, addon):
        reward = {"outfit": outfit, "addons": addon}
        # Wyrdin identifies the accessories in the final report. Carried USE
        # requires no conversation. The second grant also closes s5.
        callback = {
            "key": f"oteryn:quest-reward/m01c-illuminator-use-{slug}",
            "quest": quest, "npc": "oteryn:npc.wyrdin",
            "keywords": [], "topic": 0, "next_topic": 0,
            "carried_item": item, "take": [{"item": item, "count": 1}],
            "storage": storage(stage - 1, len(steps) if addon == 2 else stage),
            "give": None, "outfit": reward, "addon_only": True,
            "requires_outfits": [outfit], "forbids_addons": [reward],
            "achievement": "oteryn:achievement/illuminator",
            "achievement_requires_full_outfit": True,
            "reply": ["Your illuminator robes look more impressive now."],
            "sources": [
                path + f":s{stage}", items[item], wiki,
                "https://tibia.fandom.com/wiki/Between_the_Lines_Quest/Spoiler",
                crystal + (":47" if addon == 1 else ":48"), crystal + ":57-101",
            ],
        }
        if addon == 2:
            callback["requires_addons"] = [{"outfit": outfit, "addons": 1}]
            callback["sources"].append(path + ":s5")
        return {
            "key": f"s{stage}-use-{slug}",
            "completes": addon == 2,
            "trigger": {"kind": "carried_use", "callback": callback},
        }

    return {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "admission": {
                    "minimum_level": 200,
                    "premium": True,
                    "prerequisites": [{"requirement": requirement, "quest": parent}],
                },
                "tracks": [
                    {
                        "key": track,
                        "initial": 0,
                        "minimum": 0,
                        "maximum": len(recipe["stages"]),
                    }
                ],
                "stages": [
                    collect(1, "shell", shell, evidence),
                    use(2, "shell", shell, 1),
                    collect(3, "horn", horn, [path + ":s3", items[horn], wiki]),
                    use(4, "horn", horn, 2),
                ],
                "sources": [*evidence, items[horn], wiki, crystal + ":47-48"],
            }
        ],
    }


def build_inkwing(root=ROOT):
    quest = 'oteryn:quest.between_the_lines_quest'
    _, recipe = chosen(root, quest, ('s1', 'talk', 1, ['Phillip']),
                       minimum_level=200, premium=True, prerequisites=['Summon Familiar spell'])
    stage = next(row for row in recipe['stages'] if row['key'] == 's2')
    if (stage['kind'], stage['count'], stage['targets']) != ('kill', 1, ['ink traces', 'Inkwing']):
        raise ValueError('BETWEEN_THE_LINES_INKWING_RECIPE')
    prefix = 'oteryn:quest-progress/quest/between_the_lines/'
    phase, trace, kill = (prefix + name for name in ('phase', 'ink_trace', 'inkwing'))
    sources = [row for row in recipe['source_refs'] if row['provider'] == 'tibia_fandom']
    return {
        'schema': 1, 'runtime_enabled': True, 'quest': quest,
        'tracks': [{'key': kill, 'initial': 0, 'min': 0, 'max': 1}],
        'rules': [{
            'creature': 'oteryn:creature.inkwing',
            'transition': 'oteryn:quest-transition/between-the-lines/inkwing-defeat',
            'define_transition': True, 'room': None, 'epoch_tracks': [phase, trace],
            'effects': [
                {'track': phase, 'default': -1, 'from': {'kind': 'eq', 'value': 1}, 'set': 1},
                {'track': trace, 'default': -1, 'from': {'kind': 'eq', 'value': 1}, 'set': 1},
                {'track': kill, 'default': 0, 'from': {'kind': 'eq', 'value': 0}, 'set': 1},
            ],
            'chosen_stage': stage, 'sources': sources,
        }],
    }


def build_nightmare_beast():
    quest = 'oteryn:quest.the_dream_courts_quest'
    ward = 'oteryn:quest-progress/quest/u12_00/the_dream_courts/ward_stones/questline'
    return {
        'schema': 1, 'runtime_enabled': True, 'quest': quest, 'tracks': [],
        'rules': [{
            'creature': 'oteryn:creature.the_nightmare_beast',
            'transition': 'oteryn:quest-transition/dream-courts/nightmare-beast-defeat',
            'define_transition': True, 'room': None, 'epoch_tracks': [ward],
            'effects': [{'track': ward, 'default': 0, 'from': {'kind': 'eq', 'value': 2}, 'set': 3}],
            'sources': [
                'https://tibia.fandom.com/index.php?curid=86674&oldid=1197565',
                'Crystal, Global silent: crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_dream_courts/creaturescripts_dream_courts_death.lua:50-55,88-99',
            ],
        }],
    }


def bind_falconer(binding, recipe, path, route, root):
    shop = 'content/quests/task-board-catalogue.json'
    offers = [row for row in json.loads((root / shop).read_bytes())['shop_offers']
              if row['name'].startswith('Falconer (')]
    if [(row['kind'], row['appearance_or_item'], row['addon'], row['points']) for row in offers] != [
            ('Outfit', 1282, 0, 100000), ('Outfit', 1282, 1, 35000), ('Outfit', 1282, 2, 35000)]:
        raise ValueError('Falconer shop offers changed')
    wiki = 'https://tibia.fandom.com/index.php?curid=96700&oldid=1187330'
    crystal = 'crystalserver@201189f8:data/scripts/lib/task_board_shop.lua:64-90'
    binding['sources'] = [*binding['sources'], *(path + f':s{i}' for i in range(2, 6)),
                          wiki, crystal, shop, 'content/creatures/definitions/creatures-00000-00499.json']

    def hunt(number, target):
        # These two targets and counts are the chosen recipe, not weekly board rolls.
        stage = recipe['stages'][number - 1]
        if (stage['key'], stage['kind'], stage['targets']) != (f's{number}', 'kill', [target]):
            raise ValueError('Falconer hunt changed')
        slug = target.lower().replace(' ', '-')
        kills = f'oteryn:quest-progress/m01c-falconer-{slug}s'
        binding['tracks'].append({'key': kills, 'initial': 0, 'minimum': 0, 'maximum': stage['count']})
        binding['stages'].append({'key': f's{number}-{slug}', 'completes': False, 'trigger': {
            'kind': 'kill', 'counter': {
                'key': f'oteryn:quest-transition/native-kills/m01c-falconer-{slug}',
                'creature': 'oteryn:creature.' + slug.replace('-', '_'), 'track': kills,
                'gate': route, 'gate_value': number - 1, 'maximum': stage['count'],
                'advance_gate_to': number,
            },
        }})

    def guard(track, before, after):
        return {'track': track, 'minimum': before, 'maximum': before, 'set': after}

    def purchase(key, addon, storage, completes=False):
        binding['stages'].append({'key': key, 'completes': completes, 'trigger': {
            'kind': 'task_board_use', 'usage': {
                'key': f'oteryn:quest-task-board-use/m01c-falconer-{key}',
                'programme': {'purchase': {'offer': offers[addon]['id']}},
                'storage': storage, 'sources': [path + ':' + key[:2], wiki, crystal, shop],
            },
        }})

    hunt(2, 'Dragon')
    purchase('s3-base', 0, [guard(route, 2, 3)])
    hunt(4, 'Dragon Lord')
    # Either addon may come first. An already-owned receipt for the same addon
    # cannot stand in for the other one.
    held = 'oteryn:quest-progress/m01c-falconer-addons'
    binding['tracks'].append({'key': held, 'initial': 0, 'minimum': 0, 'maximum': 3})
    for addon in (1, 2):
        purchase(f's5-addon-{addon}', addon, [guard(route, 4, 4), guard(held, 0, addon)])
        purchase(f's5-addon-{addon}-last', addon,
                 [guard(route, 4, 5), guard(held, 3 - addon, 3)], completes=True)
    binding['tracks'].sort(key=lambda row: row['key'])


def build_task_board(slug, root=ROOT):
    quest, level = {
        "falconer": ("oteryn:quest.falconer_outfits_quest", 100),
        "feral-trappers": ("oteryn:quest.feral_trappers_quest", 0),
    }[slug]
    path, recipe = chosen(root, quest, ('s1', 'use', 1, ['Task Board']), level)
    raw = json.dumps(recipe, ensure_ascii=False, sort_keys=True, separators=(',', ':')).encode()
    track = f'oteryn:quest-progress/m01c-{slug}-route'
    evidence = [path+':s1', 'crates/gameplay/quests/src/quest/task_board_full.rs:StartWeekly',
        'crates/gameplay/durability/src/durability/task_board/state.rs:native receipt']
    document = {'schema':1, 'quests':[{'quest':quest, 'recipe_sha256':hashlib.sha256(raw).hexdigest(),
        'admission':{'minimum_level':level},
        'tracks':[{'key':track,'initial':0,'minimum':0,'maximum':len(recipe['stages'])}],
        'stages':[{'key':'s1-programme','completes':False,'trigger':{'kind':'task_board_use','usage':{
            'key':f'oteryn:quest-task-board-use/m01c-{slug}', 'programme':'weekly',
            'storage':[{'track':track,'minimum':0,'maximum':0,'set':1}], 'sources':evidence}}}],
        'sources':evidence}]}
    if slug == 'falconer':
        bind_falconer(document['quests'][0], recipe, path, track, root)
    if slug == 'feral-trappers':
        binding = document['quests'][0]
        stages = recipe['stages']
        shop = 'content/quests/task-board-catalogue.json'
        offers = json.loads((root / shop).read_bytes())['shop_offers']
        wiki = 'https://tibia.fandom.com/wiki/Feral_Trappers_Quest/Spoiler'
        crystal = 'https://github.com/zimbadev/crystalserver/blob/201189f8/data/scripts/lib/task_board_shop.lua#L37-L63'
        if len(stages) != 8 or stages[-1]['kind'] != 'complete':
            raise ValueError('M01C_FERAL_TRAPPERS_COMPLETION_RECIPE')
        # The personal hunts are the selected Oteryn adaptation. Only the native
        # shop handles points, outfit grants and the full-outfit achievement.
        binding['sources'] = [*evidence, *(path + ':' + row['key'] for row in stages[1:]),
                              'https://tibia.fandom.com/index.php?curid=110525&oldid=1187331',
                              wiki, crystal, shop]
        for addon, target in enumerate(('Crocodile', 'Tarantula', 'Hydra')):
            hunt_value = 2 + addon * 2
            hunt, purchase = stages[hunt_value - 1:hunt_value + 1]
            if (hunt['kind'], hunt['count'], hunt['targets']) != ('kill', 25, [target]):
                raise ValueError('M01C_FERAL_TRAPPERS_HUNT_RECIPE')
            creature = target.lower()
            kills = f'oteryn:quest-progress/m01c-feral-trappers-{creature}s'
            binding['tracks'].append({'key': kills, 'initial': 0, 'minimum': 0, 'maximum': hunt['count']})
            binding['stages'].append({'key': f's{hunt_value}-{creature}', 'completes': False, 'trigger': {
                'kind': 'kill', 'counter': {
                    'key': f'oteryn:quest-transition/native-kills/m01c-feral-trappers-{creature}',
                    'creature': f'oteryn:creature.{creature}', 'track': kills, 'gate': track,
                    'gate_value': hunt_value - 1, 'maximum': hunt['count'], 'advance_gate_to': hunt_value,
                },
            }})
            part = ('Base Outfit', 'Addon 1', 'Addon 2')[addon]
            offer, = (row for row in offers if row['name'] == f'Feral Trapper ({part})')
            if (offer['kind'], offer['addon'], purchase['kind']) != ('Outfit', addon, 'use'):
                raise ValueError('M01C_FERAL_TRAPPERS_SHOP_RECIPE')
            # s7 and s8 are one receipt: the final addon completes the quest.
            final = addon == 2
            sources = [path + ':' + purchase['key'], shop + f":offer-{offer['id']}", crystal, wiki]
            if final:
                sources.append(path + ':s8')
            suffix = ('base', 'addon-1', 'addon-2')[addon]
            binding['stages'].append({
                'key': f"{purchase['key']}-{suffix}", 'completes': final,
                'trigger': {'kind': 'task_board_use', 'usage': {
                    'key': f'oteryn:quest-task-board-use/m01c-feral-trappers-{suffix}',
                    'programme': {'purchase': {'offer': offer['id']}},
                    'storage': [{'track': track, 'minimum': hunt_value, 'maximum': hunt_value,
                                 'set': len(stages) if final else hunt_value + 1}],
                    'sources': sources,
                }},
            })
        binding['tracks'].sort(key=lambda row: row['key'])
    return document



def build_ancient_aucar(root=ROOT):
    quest = "oteryn:quest.ancient_aucar_outfits_quest"
    requirement = "Galthen and the City of Gold"
    parent = "oteryn:quest.adventures_of_galthen_quest"
    path, recipe = chosen(
        root,
        quest,
        ("s1", "kill", 1, ["Ahau", "The Living Idol of Tukh"]),
        premium=True,
        prerequisites=[requirement],
    )
    parents = [
        p.relative_to(root).as_posix()
        for p in sorted((root / "content/quests/definitions").glob("quests-*.json"))
        for record in json.loads(p.read_bytes())["records"]
        if record["definition"]["identity"]["key"] == parent
    ]
    bosses = [
        (p.relative_to(root).as_posix(), record["definition"]["identity"]["key"])
        for p in sorted(
            (root / "content/creatures/definitions").glob("creatures-*.json")
        )
        for record in json.loads(p.read_bytes())["records"]
        if record.get("authoring", {})
        .get("profile", {})
        .get("details", {})
        .get("display_name")
        == "Ahau"
    ]
    if len(parents) != 1 or bosses != [
        (
            "content/creatures/definitions/creatures-00000-00499.json",
            "oteryn:creature.ahau",
        )
    ]:
        raise ValueError("M01C_AUCAR_NATIVE_IDENTITIES")
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    prefix = "oteryn:quest-progress/m01c-ancient-aucar-"
    transition = "oteryn:quest-transition/native-kills/m01c-ancient-aucar-"
    # Source-room bounds from the pinned Crystal lever captures. The parent
    # report is still inactive, so the encounter itself supplies chapter credit.
    ahau = {"minimum": [33999, 31692, 10], "maximum": [34018, 31705, 10]}
    mitmah = {"minimum": [34054, 31400, 11], "maximum": [34081, 31419, 11]}
    body = [(1, 40532), (2, 40533), (3, 40531), (4, 40534)]
    tracks = [
        {
            "key": prefix + "route",
            "initial": 0,
            "minimum": 0,
            "maximum": len(recipe["stages"]),
        }
    ]
    tracks.extend(
        {"key": prefix + key, "initial": 0, "minimum": 0, "maximum": 1}
        for key in ("kills", "addons", "addon1", "addon2")
    )
    stages = [
        {
            "key": "s1-ahau",
            "completes": False,
            "trigger": {
                "kind": "kill",
                "counter": {
                    "key": transition + "ahau",
                    "creature": bosses[0][1],
                    "track": prefix + "kills",
                    "gate": prefix + "route",
                    "gate_value": 0,
                    "minimum": 0,
                    "maximum": 1,
                    "advance_gate_to": 1,
                    "death_area": ahau,
                    "prerequisite_checkpoint": True,
                },
            },
        }
    ]
    finishes = []
    for addon, creature, area, equipped in (
        (1, bosses[0][1], ahau, body),
        (2, "oteryn:creature.mitmah_vanguard", mitmah, ()),
    ):
        counter = {
            "key": transition + f"addon{addon}",
            "creature": creature,
            "track": prefix + f"addon{addon}",
            "gate": prefix + ("addon2" if addon == 1 else "addons"),
            "gate_value": 0,
            "minimum": 0,
            "maximum": 1,
            "death_area": area,
            "prerequisite_checkpoint": True,
            "outfit_reward": {
                "outfit": {"outfit": "oteryn:outfit.ancient_aucar", "addons": addon},
                "consume_equipped": [
                    {"slot": slot, "item": f"oteryn:item.tibia.i{item}"}
                    for slot, item in equipped
                ],
            },
        }
        if not equipped:
            del counter["outfit_reward"]["consume_equipped"]
        stages.append(
            {
                "key": f"addon{addon}",
                "completes": False,
                "trigger": {"kind": "kill", "counter": counter},
            }
        )
        # Either addon can be last. Ahau must check and consume the set in
        # the completing transaction. Vanguard already grants its addon on
        # every eligible first kill, so its second counter only records s6.
        key = "s6-ahau" if addon == 1 else "s6-mitmah"
        finish = {
            **counter,
            "key": transition + key,
            "gate": prefix + ("addon2" if addon == 1 else "addon1"),
            "gate_value": 1,
            "track": prefix + "addons",
        }
        if addon == 2:
            del finish["outfit_reward"]
        finishes.append(
            {
                "key": key,
                "completes": True,
                "trigger": {"kind": "kill", "counter": finish},
            }
        )
    stages.extend(finishes)
    return {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "admission": {
                    "minimum_level": 0,
                    "premium": True,
                    "prerequisites": [{"requirement": requirement, "quest": parent}],
                },
                "tracks": tracks,
                "stages": stages,
                "sources": [
                    path + ":s1",
                    path + ":s6",
                    bosses[0][0] + ":Ahau",
                    parents[0] + ":City of Gold",
                    "docs/reference/content-prep/M25-boss2-sources.md:Crystal arena bounds",
                    "https://www.tibiawiki.com.br/index.php?curid=58011&oldid=409735",
                    "https://tibia.fandom.com/index.php?curid=101462&oldid=1045730",
                    "https://tibia.fandom.com/index.php?curid=101463&oldid=1045728",
                    "https://tibia.fandom.com/wiki/Warrior_of_the_Iks",
                ],
            }
        ],
    }


def build_draconia(root=ROOT):
    quest = "oteryn:quest.draconia_quest"
    path, recipe = chosen(
        root, quest, ("s1", "use", 1, ["Key 3012", "Hellgate", "Draconia"])
    )
    sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
    import world_region_codec as codec

    capture_path = "tools/content-schema/world-authoring/samples/m01c-key-doors.json"
    capture = json.loads((root / capture_path).read_bytes())
    doors = [row for row in capture["bindings"] if row["key_number"] == 3012]
    if {tuple(row["position"]) for row in doors} != {
        (32675, 31649, 10),
        (32676, 31671, 10),
    }:
        raise ValueError("M01C_DRACONIA_SOURCE_DOORS")
    index = json.loads((root / "content/world/placements/index.json").read_bytes())
    track = "oteryn:quest-progress/m01c-draconia-route"
    stages = []
    for door in doors:
        x, y, z = door["position"]
        region = f"content/world/placements/region-z{z:02d}-x{x // 256:03d}-y{y // 256:03d}.b3"
        decoded = codec.decode_region((root / region).read_bytes())
        matches = [
            (ordinal, attrs)
            for _, tiles in decoded[3]
            for tx, ty, _, house, _, items in tiles
            if (tx, ty) == (x, y) and not house
            for ordinal, (palette, _, attrs) in enumerate(
                item for item in items if not item[1]
            )
            if index["palette"][palette]["source_item_id"] == 5097
        ]
        if len(matches) != 1 or (matches[0][1] or {}).get("action") != 3012:
            raise ValueError("M01C_DRACONIA_NATIVE_DOOR_ACTION")
        placement = (x << 32) | (y << 16) | (z << 8) | matches[0][0]
        stages.append(
            {
                "key": f"s1-key-{x}-{y}",
                "completes": False,
                "trigger": {
                    "kind": "door_use",
                    "usage": {
                        "key": f"oteryn:quest-door-use/m01c-draconia-{x}-{y}",
                        "native_placement_key": placement,
                        "key_number": 3012,
                        "storage": [
                            {"track": track, "minimum": 0, "maximum": 0, "set": 1}
                        ],
                        "sources": [
                            capture_path + ":key3012",
                            region + f":{x},{y},{z}",
                        ],
                    },
                },
            }
        )
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    return {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "tracks": [
                    {
                        "key": track,
                        "initial": 0,
                        "minimum": 0,
                        "maximum": len(recipe["stages"]),
                    }
                ],
                "stages": stages,
                "sources": [path + ":s1", capture_path],
            }
        ],
    }


def build_dragon_corpse(root=ROOT):
    quest = "oteryn:quest.dragon_corpse_quest"
    path, recipe = chosen(root, quest, ("s1", "explore", 1, ["Rookgaard bear cave"]))
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    prefix = "oteryn:quest-progress/chosen-source/dragon_corpse_quest/"
    wiki = "https://tibia.fandom.com/index.php?curid=2483&oldid=748511"

    def storage(tail, before, after, preserve=False):
        return {
            "track": prefix + tail,
            "minimum": before,
            "maximum": before,
            "set": after,
            "preserve": preserve,
        }

    stages = []
    for key, x, y, z, ordinal, result, tools, guards in (
        (
            "shovel",
            32166,
            32216,
            8,
            0,
            594,
            (3457, 5710, 9594, 9596, 9598),
            [storage("s1", 1, 1, True), storage("s2/shoveled", 0, 1)],
        ),
        *(
            (
                f"scythe-{x}",
                x,
                32214,
                9,
                1,
                3651,
                (3453, 9596),
                [storage("s1", 1, 1, True), storage("s2", 0, 1)],
            )
            for x in range(32170, 32173)
        ),
    ):
        stages.append(
            {
                "key": f"s2-{key}",
                "completes": False,
                "trigger": {
                    "kind": "terrain_use",
                    "usage": {
                        "key": f"oteryn:quest-terrain-use/dragon-corpse-{key}",
                        "tools": [
                            {
                                "key": f"oteryn:item.tibia.i{i}",
                                "revision": "definition-r1",
                            }
                            for i in tools
                        ],
                        "placement_key": (x << 32) | (y << 16) | (z << 8) | ordinal,
                        "result": result,
                        "storage": guards,
                        "sources": [
                            wiki,
                            f"content/world/placements/region-z{z:02d}-x125-y125.b3:{x},{y},{z}",
                        ],
                    },
                },
            }
        )
    return {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "tracks": [
                    {"key": prefix + t, "initial": 0, "minimum": 0, "maximum": 1}
                    for t in ("s1", "s2", "s2/shoveled")
                ],
                "stages": stages,
                "sources": [path + ":s2", wiki],
            }
        ],
    }


def build_demon_wars(root=ROOT):
    path = "content/quests/definitions/quests-00200-00299.json"
    quest = "oteryn:quest.authored.demon_wars_world_change"
    definition = next(
        row["definition"]
        for row in json.loads((root / path).read_bytes())["records"]
        if row["definition"]["identity"]["key"] == quest
    )
    recipe = definition["recipe"]
    expected = [
        ("talk", 1, "A Dark Priestess"),
        ("kill", 20, "Shaburak Demon"),
        ("kill", 1, "Shaburak Lord"),
        ("kill", 1, "Shaburak Prince"),
        ("complete", 1, "A Dark Priestess"),
    ]
    if [
        (stage["kind"], stage["count"], stage["targets"][0])
        for stage in recipe["stages"]
    ] != expected:
        raise ValueError("Demon Wars chosen trial changed")
    sources = [
        path + ": chosen Demon Wars trial",
        "https://tibia.fandom.com/index.php?curid=54700&oldid=880733",
        "content/encounters/world-changes/credited-kills.json: Demonwar Dungeon",
    ]
    prefix = "oteryn:quest-progress/demon-wars/trial/"
    phase = prefix + "phase"
    tracks = [{"key": phase, "initial": 0, "minimum": 0, "maximum": 5}]

    def dialogue(stage, name, before, reply):
        completes = name == "report"
        return {
            "key": stage,
            "completes": completes,
            "trigger": {
                "kind": "npc_dialogue",
                "callback": {
                    "key": f"oteryn:quest-reward/demon-wars/{name}",
                    "quest": quest,
                    "npc": "oteryn:npc.a_dark_priestess",
                    "keywords": [f"demon war {name}"],
                    "topic": 0,
                    "next_topic": 0,
                    "storage": [
                        {
                            "track": phase,
                            "minimum": before,
                            "maximum": before,
                            "set": before + 1,
                        }
                    ],
                    "requires_premium": True,
                    "take": [],
                    "give": None,
                    "outfit": None,
                    "achievement": None,
                    "completes": completes,
                    "reply": [reply],
                    "sources": sources,
                },
            },
        }

    stages = [
        dialogue(
            "s1",
            "briefing",
            0,
            "In the west tower, defeat twenty Shaburak demons, then a lord, then a prince. Return to me to report.",
        )
    ]
    for step, (creature, goal) in enumerate(
        (("demon", 20), ("lord", 1), ("prince", 1)), 1
    ):
        track = prefix + creature
        tracks.append({"key": track, "initial": 0, "minimum": 0, "maximum": goal})
        stages.append(
            {
                "key": f"s{step + 1}",
                "completes": False,
                "trigger": {
                    "kind": "kill",
                    "counter": {
                        "key": f"oteryn:quest-transition/native-kills/demon-wars/{creature}",
                        "creature": f"oteryn:creature.shaburak_{creature}",
                        "track": track,
                        "gate": phase,
                        "gate_value": step,
                        "advance_gate_to": step + 1,
                        "maximum": goal,
                        "death_area": {
                            "minimum": [33218, 31911, 12],
                            "maximum": [33307, 31959, 14],
                        },
                    },
                },
            }
        )
    stages.append(
        dialogue(
            "s5",
            "report",
            4,
            "You have completed the western tower trial. I have recorded your report.",
        )
    )
    raw = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    return {
        "schema": 1,
        "quests": [
            {
                "quest": quest,
                "recipe_sha256": hashlib.sha256(raw).hexdigest(),
                "admission": {"minimum_level": 0, "premium": True},
                "tracks": tracks,
                "stages": stages,
                "sources": sources,
            }
        ],
    }


def content(check=False):
    documents = [(OUTPUT, build()), (Path('content/quests/authored-bindings/qmech-m01c-fanfare.json'), build_fanfare()), (Path('content/quests/authored-bindings/qmech-m01c-black-knight.json'), build_black_knight()), (Path('content/quests/authored-bindings/qmech-m01c-grimvale.json'), build_grimvale()), (Path('content/quests/authored-bindings/qmech-m01c-decaying-defender.json'), build_decaying_defender()), (Path('content/quests/authored-bindings/qmech-m01c-illuminator.json'), build_illuminator())]
    documents.extend((Path(f'content/quests/authored-bindings/qmech-m01c-{slug}.json'), build_task_board(slug)) for slug in ('falconer', 'feral-trappers'))
    documents.append((Path('content/quests/authored-bindings/qmech-m01c-draconia.json'), build_draconia()))
    documents.append((Path('content/quests/authored-bindings/qmech-m01c-ancient-aucar.json'), build_ancient_aucar()))
    documents.append((Path('content/quests/native-death-bindings/between-the-lines.json'), build_inkwing()))
    documents.append((Path('content/quests/native-death-bindings/dream-courts.json'), build_nightmare_beast()))
    documents.append((Path('content/quests/authored-bindings/demon-wars.json'), build_demon_wars()))
    for output, value in documents:
        path = ROOT / output
        if check:
            if not path.is_file() or json.loads(path.read_bytes()) != value:
                raise ValueError("M01C_NATIVE_ENTRY_BINDING_DRIFT")
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(
                json.dumps(
                    value, ensure_ascii=False, sort_keys=True, separators=(",", ":")
                )
                + "\n"
            )
    print(f"PASS native entry and trial bindings={len(documents)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["content"])
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    content(args.check)
