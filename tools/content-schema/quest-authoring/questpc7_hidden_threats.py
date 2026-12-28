"""Hidden Threats follows the source Tibia Tales journal and retained Corym Mines tiles."""

import hashlib
import json
import sys

CRYSTAL = "201189f871d23597b82caf88fd611454a2ddefb8"
TRACK = "oteryn:quest-progress/quest/u11_50/hidden_threats/"
QUEST_LINE = TRACK + "quest_line"
FORGE_USES = TRACK + "forge_uses"
CHESTS = "oteryn:reward-claim.quest.u11_50.hidden_threats.rewards."


def position(x, y, z):
    return {"x": x, "y": y, "floor": -z}


def storage(track, minimum, maximum, value, **options):
    return dict(track=track, minimum=minimum, maximum=maximum, set=value, **options)


def item(number):
    return f"oteryn:item.tibia.i{number}"


def tool(number, replacement=None, *, reusable=False, alternatives=()):
    return {
        "item": item(number),
        "count": 1,
        "selected_instance": True,
        "replacement": item(replacement) if replacement else None,
        "reusable": reusable,
        "alternatives": [item(number) for number in alternatives],
    }


def callback(name, trigger, selector, storage, sources, **terms):
    return dict(
        key="oteryn:quest-callback/hidden-threats/" + name,
        quest="oteryn:quest.tibia_tales",
        trigger=trigger,
        selector=selector,
        storage=storage,
        sources=sources,
        requires_world_admission=True,
        reversible=False,
        passages=[],
        offerings=[],
        **({"return_on_failure": False} | terms),
    )


def source(file, lines):
    return f"crystal:{CRYSTAL}:data-global/scripts/quests/hidden_threats/{file}.lua:{lines}"


def fragment_alias():
    # The valuables callback owns use only at programme 1. Outside that
    # activation the same untagged chest falls through to the once-only claim.
    return {
        "schema": 1,
        "aliases": [
            {
                "claim": CHESTS + "key_fragment01",
                "expected_revision": "reward-claim-r1",
                "expected_source_uid": 6095,
                "project_position": {"x": 33080, "y": 32014, "z": 13},
                "appearance": 2469,
                "ordinal": 1,
                "sources": [
                    f"crystal:{CRYSTAL}:data-global/startup/tables/chest.lua:1309-1315",
                    "content/world/placements/region-z13-x129-y125.b3:33080,32014,13 ordinal 1",
                ],
            }
        ],
    }


def build(root):
    sys.path.insert(0, str(root / "tools/content-schema/world-authoring"))
    import world_region_codec as codec

    placement = root / "content/world/placements"
    palette = json.loads((placement / "index.json").read_bytes())["palette"]
    regions = {}

    def site(x, y, z, appearance, ordinal, action=None):
        name = codec.region_name(z, x // 256, y // 256)
        if name not in regions:
            raw = (placement / name).read_bytes()
            regions[name] = (
                {
                    (a, b): [entry for entry in entries if entry[1] == 0]
                    for _, tiles in codec.decode_region(raw)[3]
                    for a, b, _, _, _, entries in tiles
                },
                hashlib.sha256(raw).hexdigest(),
            )
        cells, digest = regions[name]
        index, _, attrs = cells[x, y][ordinal]
        if (
            palette[index]["source_item_id"] != appearance
            or (attrs or {}).get("action") != action
        ):
            raise ValueError(f"Hidden Threats placement drift at {(x, y, z, ordinal)}")
        selector = {
            "position": position(x, y, z),
            "appearance": appearance,
            "action": action,
        }
        return selector, f"content/world/placements/{name}:1:sha256:{digest}"

    rows = []
    forge = source("action-key_forge", "3-35")
    wiki = "https://www.tibiawiki.com.br/index.php?oldid=428297"

    def forging(name, selector, selected, sources, **effects):
        rows.append(
            callback(
                name,
                "use",
                selector,
                [
                    storage(QUEST_LINE, 3, 5, 3, preserve=True),
                    storage(FORGE_USES, 0, 2147483646, 1, increment=True),
                ],
                sources,
                item_on_target=selected,
                effects=effects,
                track_initials={FORGE_USES: 0},
            )
        )

    for i, rusted in enumerate((27261, 27262), 1):
        forging(
            f"polish-{i}",
            {},
            tool(27270, reusable=True),
            [wiki, f"crystal:{CRYSTAL}:data/items/items.xml:51735-51760"],
            carried_target_transform={"from": item(rusted), "to": item(rusted + 2)},
        )

    # Both pinned donor item registries leave the lava's decay unconfigured.
    # Crystal's startDecay performs no mutation for that target.
    lava, lava_proof = site(33052, 31998, 13, 7823, 1)
    for name, carried, heated in [("first", 27263, 27266), ("second", 27264, 27265)]:
        forging("heat-" + name, lava, tool(carried, heated), [forge, lava_proof])
    for heated in (27265, 27266):
        forging(
            f"merge-{heated}",
            {},
            tool(27265, alternatives=(27266,)),
            [forge],
            carried_target_transform={"from": item(heated), "to": item(27267)},
        )

    for name, cell, ordinal, appearance, before, after, magic in [
        ("hammer", (33054, 31997, 13), 3, 3458, 27267, 27268, 4),
        ("quench", (33050, 31999, 13), 0, 10113, 27268, 27269, 3),
    ]:
        selector, witness = site(*cell, appearance, ordinal)
        forging(
            name,
            selector,
            tool(before, after),
            [forge, witness],
            magic={"position": selector["position"], "effect": magic},
        )

    for i, (x, y, appearance) in enumerate(
        [(33025, 32008, 1642), (33045, 32007, 1642), (33001, 32047, 1644)], 1
    ):
        selector, witness = site(x, y, 12, appearance, 1, 45973 + i)
        rows.append(
            callback(
                f"works-door-{i}",
                "use",
                selector,
                [storage(TRACK + f"corym_works_door0{i}", -1, -1, 1)],
                [source("action-corym_works_doors", "3-23"), witness],
                item_on_target=tool(27269, reusable=True),
                success_message="The forged key unlocks the door.",
            )
        )

    for i, (x, y, appearance) in enumerate(
        [
            (33079, 32014, 10113),
            (33079, 32015, 10113),
            (33080, 32015, 10113),
            (33032, 32050, 103),
            (33032, 32051, 103),
        ],
        1,
    ):
        selector, witness = site(x, y, 13, appearance, 0)
        rows.append(
            callback(
                f"fragments-{i}",
                "step_out",
                selector,
                [storage(QUEST_LINE, 2, 2, 3)],
                [source("movement-chests_check", "3-20"), witness],
                effects={
                    "required_claimed_rewards": [
                        CHESTS + "key_fragment01",
                        CHESTS + "key_fragment02",
                    ]
                },
            )
        )

    rescue = TRACK + "corym_rescue_mission"
    for i, (x, y, ordinal) in enumerate([(33040, 32081, 2), (33039, 32103, 1)], 1):
        selector, witness = site(x, y, 12, 1949, ordinal)
        rows.append(
            callback(
                f"cave-spider-{i}",
                "step_in",
                selector,
                [storage(rescue, 9, 9, 10)],
                [source("movement-cave_spider_room", "3-63"), witness],
                effects={
                    "encounter": {
                        "minimum_level": 1,
                        "players": [
                            {
                                "from": selector["position"],
                                "to": position(33023, 32106, 12),
                            }
                        ],
                        "monsters": [
                            {
                                "position": position(33034, 32107, 12),
                                "creature": "oteryn:creature.cave_spider",
                            },
                            *[
                                {
                                    "position": position(33029, row, 12),
                                    "creature": "oteryn:creature.tarantula",
                                }
                                for row in (32103, 32107, 32111)
                            ],
                        ],
                        "room_min": position(33011, 32097, 12),
                        "room_max": position(33051, 32117, 12),
                        "return_after_ms": 300000,
                        "return_position": position(33056, 32004, 11),
                    }
                },
                return_on_failure=True,
                failure_teleport=position(33056, 32004, 11),
            )
        )
    return rows
