"""Exact pinned source bindings for the QENGINE-1 shared access operations."""

import argparse
import json
from pathlib import Path

from quest_native_witness import source_shard_digest

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/quests/shared-access-callbacks.json"
PIN = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"


def position(x, y, z):
    return {"x": x, "y": y, "floor": -z}


def callback(
    name,
    quest,
    trigger,
    source,
    *,
    unique=None,
    action=None,
    at=None,
    appearance=None,
    lever=None,
    reversible=False,
    passages=None,
    teleport=None,
    **effects,
):
    return {
        "key": "oteryn:quest-callback/" + name,
        "quest": "oteryn:quest." + quest,
        "trigger": trigger,
        "selector": {
            "position": at,
            "unique": unique,
            "action": action,
            "appearance": appearance,
        },
        "lever": lever,
        "reversible": reversible,
        "passages": passages or [],
        "teleport": teleport,
        "storage": [],
        "offerings": [],
        "return_on_failure": False,
        "failure_message": None,
        "effects": {
            "transform": None,
            "facing": None,
            "magic": None,
            "portals": None,
            "item_cycle": None,
            "encounter": None,
        }
        | effects,
        "sources": [PIN + source],
    }


def document():
    thais = "data-global/scripts/quests/thais_lighthouse/"
    stairs = [{"position": position(32225, 32282, 9), "appearance": 429, "replacement": 7767}]
    rows = [
        callback(
            "thais-lighthouse-plate" + suffix,
            "thais_lighthouse_quest",
            trigger,
            thais + "movement-stair.lua:" + lines,
            unique=25010,
            appearance=431,
            at=position(32225, 32268, 9),
            passages=stairs,
            transform=appearance,
        )
        for suffix, trigger, appearance, lines in [
            ("", "step_in", 430, "6-16"),
            ("-out", "step_out", 431, "24-33"),
        ]
    ]
    rows.append(
        callback(
            "thais-lighthouse-portals",
            "thais_lighthouse_quest",
            "use",
            thais + "action-lever.lua:17-46",
            unique=30005,
            appearance=2772,
            at=position(32225, 32285, 10),
            lever=[2772, 2773],
            reversible=True,
            portals={
                "appearance": 1949,
                "lifetime_us": None,
                "portals": [
                    {
                        "position": position(32232, 32276, 9),
                        "destination": position(32225, 32274, 10),
                    },
                    {
                        "position": position(32225, 32276, 10),
                        "destination": position(32230, 32276, 9),
                    },
                ],
            },
        )
    )
    rows.append(
        callback(
            "triangle-tower-lever",
            "triangle_tower_quest",
            "use",
            "data-global/scripts/quests/triangle_tower_quest/actions_triangle_tower_lever.lua:3-18",
            unique=30034,
            appearance=2772,
            at=position(32573, 32121, 7),
            lever=[2772, 2773],
            reversible=True,
            item_cycle={
                "position": position(32566, 32119, 7),
                "remove": 1270,
                "create": 1025,
            },
        )
    )
    for x, appearance in [(32353, 1930), (32354, 1931)]:
        rows.append(
            callback(
                f"scale-armor-well-{x}",
                "scale_armor_quest",
                "use",
                "data-global/scripts/actions/other/down_floor.lua:1-11",
                action=102,
                at=position(x, 32131, 8),
                appearance=appearance,
                teleport=position(x + 1, 32131, 9),
            )
        )
    rows.append(
        callback(
            "bear-room-stone-switch",
            "bear_room_quest",
            "use",
            "data-global/scripts/actions/rookgaard/bear_room_quest/bear_room_quest_stone.lua:1-15",
            action=30006,
            appearance=2772,
            at=position(32148, 32105, 11),
            lever=[2772, 2773],
            reversible=True,
            scene={
                "open": [{"position": position(32145, 32101, 11), "remove": 1791}],
                "close": [{"position": position(32145, 32101, 11), "create": 1791, "passable": False}],
                "evacuate_close": [{
                    "from": position(32145, 32101, 11),
                    "players_to": position(32145, 32102, 11),
                    "creatures_to": position(32145, 32102, 11),
                    "all": False,
                }],
            },
        )
    )
    for name, at, to, facing, splash in [
        ("cliff", (32966, 32626, 5), (32968, 32626, 5), None, (32968, 32626, 5)),
        ("splash", (32968, 32630, 7), None, None, (32968, 32630, 7)),
        ("cave-entry", (32968, 32629, 7), (32968, 32631, 8), "south", None),
        ("cave-exit", (32967, 32630, 8), (32971, 32620, 8), "east", None),
    ]:
        rows.append(
            callback(
                "waterfall-" + name,
                "waterfall_quest",
                "step_in",
                "data-global/scripts/quests/waterfall/movements_waterfall.lua:16-32",
                action=50022,
                at=position(*at),
                teleport=position(*to) if to else None,
                facing=facing,
                magic={"position": position(*splash), "effect": 54} if splash else None,
            )
        )
    # The UID30015 data-crystal example is a different map, not the global encounter.
    rows.append(
        callback(
            "annihilator-entry",
            "the_annihilator",
            "use",
            "data-global/scripts/quests/the_annihilator/lever.lua:1-84",
            unique=30025,
            appearance=2772,
            at=position(33226, 31671, 13),
            lever=[2772, 2773],
            encounter={
                "busy": "A team is already inside the quest room.",
                "minimum_level": 100,
                "players": [
                    {"from_": position(x, 31671, 13), "to": position(x - 3, 31659, 13)}
                    for x in [33225, 33224, 33223, 33222]
                ],
                "monsters": [
                    {
                        "position": position(x, y, 13),
                        "creature": "oteryn:creature.angry_demon",
                    }
                    for x, y in [
                        (33219, 31657),
                        (33221, 31657),
                        (33223, 31659),
                        (33224, 31659),
                        (33220, 31661),
                        (33222, 31661),
                    ]
                ],
                "room_min": position(33217, 31655, 13),
                "room_max": position(33225, 31663, 13),
            },
        )
    )
    rows.append(
        callback(
            "ghoul-room-well",
            "ghoul_room_quest",
            "use",
            "data-global/scripts/actions/other/teleport_draw_well.lua:1-14",
            at=position(32508, 32176, 13),
            appearance=1931,
            action=1000,
            teleport=position(32508, 32176, 14),
        )
    )
    for x, y in [(33092, 32061), (33067, 32121), (33026, 32183)]:
        gas = callback(
            f"rafzan-swamp-gas-{x}-{y}",
            "goblin_merchant_quest",
            "use",
            "data/items/items.xml:item-17681",
            at=position(x, y, 7),
            appearance=17681,
        )
        gas["sources"].extend(
            [
                "https://www.tibiawiki.com.br/index.php?title=Task:Rafzan&oldid=401277",
                "content/world/placements/region-z07-x129-y125.b3",
            ]
        )
        gas["requires_world_admission"] = True
        gas["storage"] = [
            {
                "track": "oteryn:quest-progress/questpc7/goblin/odours",
                "minimum": 1,
                "maximum": 1,
                "set": 2,
            },
        ]
        gas["item_on_target"] = {
            "item": "oteryn:item.tibia.i17672",
            "count": 1,
            "replacement": "oteryn:item.tibia.i17673",
            "target_replacement": None,
            "selected_instance": True,
        }
        rows.append(gas)
    classic = (
        ROOT
        / "tools/content-schema/world-authoring/samples/quest-chest-bindings/classic-quests.json"
    )
    quest_shard = "content/quests/definitions/quests-00000-00099.json"
    quest_bytes = (ROOT / quest_shard).read_bytes()
    quest_digest = source_shard_digest(quest_bytes)
    quest_indices = {
        row["definition"]["identity"]["key"]: index
        for index, row in enumerate(json.loads(quest_bytes)["records"])
    }
    readings = json.loads(Path(__file__).with_name("classic-quest-readings.json").read_bytes())
    for prop in json.loads(classic.read_bytes())["wiki_items"]:
        if "read_callback" not in prop:
            continue
        (item,) = prop["items"]
        row = callback(
            prop["read_callback"],
            prop["quest"],
            "use",
            "",
            at=position(*prop["position"]),
            appearance=item["appearance"],
        )
        index = quest_indices[row["quest"]]
        row["sources"] = [
            f"canonical:{quest_shard}:1#/records/{index}/definition:sha256:{quest_digest}",
            prop["source"],
            classic.relative_to(ROOT).as_posix(),
        ]
        row["success_message"] = item["attrs"]["text"]
        if row["key"] == "oteryn:quest-callback/iron-helmet-porgol-account":
            row["success_message"] = readings["iron_helmet"]["text"]
            row["sources"][1] = readings["iron_helmet"]["source"]
        elif row["key"] == "oteryn:quest-callback/isle-of-the-mists-book":
            island = readings["isle_of_the_mists"]
            row["sources"].insert(2, island["source"])
            start = position(32831, 32294, 7)
            destination = position(32858, 32336, 7)
            rows.append({
                "key": "oteryn:quest-callback/isle-of-the-mists-entry",
                "quest": row["quest"], "trigger": "step_in",
                "selector": {"position": start,
                             "native": {"position": start, "ordinal": 1, "appearance": 1949}},
                "reversible": False, "passages": [], "teleport": destination,
                "storage": [], "offerings": [], "return_on_failure": True,
                "sources": island["entry_sources"],
                "effects": {"base_vocation": "druid",
                            "step_in_transition": {"teleport": {"destination": destination}}},
            })
        rows.append(row)
    import questpc2_access

    questpc2_access.extend(rows, callback, position)
    import galthen_world

    galthen_world.extend(ROOT, rows, callback, position)
    for row in rows:
        encounter = row["effects"].get("encounter")
        if encounter:
            for player in encounter["players"]:
                player["from"] = player.pop("from_")
    # All anniversary counterparts share one immutable authored owner.
    import qm03_world_admission

    for entrance in qm03_world_admission.callbacks(ROOT):
        if entrance["quest"] == "oteryn:quest.the_pits_of_inferno_quest":
            entrance["storage"][0]["minimum"] = 0
            entrance["track_initials"] = {entrance["storage"][0]["track"]: 0}
            rows.append(entrance)
    import q115_pits_route

    rows.extend(q115_pits_route.callbacks(ROOT, callback, position))
    # Asura's explicit authored binding owns the same native entry and tracks.
    # Verify equivalent behaviour before leaving registration to that owner.
    import engenc_asura_entry
    import questpc_explore_bindings

    for row in questpc_explore_bindings.callbacks(ROOT):
        if (row["key"].startswith("oteryn:quest-callback/m01b/grave-danger/s1/")
                and row["key"].rsplit("/", 1)[1] in {"femor-hills", "ice-islands", "orclands", "vengoth"}):
            row["storage"].append({
                "track": "oteryn:quest-progress/quest/u12_20/grave_danger/questline",
                "minimum": 0, "maximum": 0, "set": 0, "preserve": True,
            })
        if row["key"] == engenc_asura_entry.ENTRY:
            asura = json.loads((ROOT / engenc_asura_entry.OUTPUT).read_bytes())["quests"][0][
                "stages"
            ][0]["trigger"]["callback"]
            if {key: value for key, value in row.items() if key != "sources"} != {
                key: value for key, value in asura.items() if key != "sources"
            }:
                raise ValueError("Asura entry owners disagree")
        else:
            rows.append(row)
    import questpc_iceberg_approaches

    rows.extend(questpc_iceberg_approaches.route(ROOT))
    import qmech_m03_entry_bindings

    # Machine counterparts belong to the authored owner; retain the separate
    # source-position Pits entrance and its live Character requirements here.
    rows.extend(
        row
        for row in qmech_m03_entry_bindings.callbacks(ROOT)
        if row["quest"] != "oteryn:quest.25_years_of_tibia_quest"
    )
    erayo = callback(
        "assassin-erayo-house",
        "assassin_outfit",
        "step_in",
        "data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua:1-18",
        # B3 z07-x127-y128 ordinal 0 is down stair 485. The z08
        # counterpart at the same x/y has north stair 1947, so descent
        # lands one tile south through the native floor-change rule.
        teleport=position(32517, 32910, 8),
        teleport_effect=3,
    )
    erayo["selector"]["native"] = {
        "position": position(32517, 32909, 7),
        "ordinal": 0,
        "appearance": 485,
    }
    erayo.update(
        character_requirements={
            "step_any": {
                # The donor checks the active ring id. Oteryn's carryable ring
                # transforms between 3049 and that equipped form (3086).
                "carried_items": ["oteryn:item.tibia.i3049", "oteryn:item.tibia.i3086"],
                "active_condition": "invisible",
            },
        },
        return_on_failure=True,
        failure_teleport=position(32519, 32914, 7),
        failure_message="Erayo spotted you at the entrance.",
    )
    rows.append(erayo)
    # Keep the island's entrance and its book in journey order (stable sort).
    order = {"oteryn:quest-callback/isle-of-the-mists-entry": "oteryn:quest-callback/isle-of-the-mists-book"}
    return {"schema": 1, "callbacks": sorted(rows, key=lambda row: order.get(row["key"], row["key"]))}


def registered_callbacks():
    """Return both real registration owners for integration validation."""
    import qm03_world_admission

    authored = qm03_world_admission.machine_document(ROOT)
    return document()["callbacks"] + [
        stage["trigger"]["callback"] for quest in authored["quests"] for stage in quest["stages"]
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    import qm03_world_admission
    import q115_pits_route

    for name, npc_document in q115_pits_route.npc_documents(PIN).items():
        path = ROOT / name
        generated = json.dumps(npc_document, ensure_ascii=False, indent=2) + "\n"
        if args.check:
            if path.read_text() != generated:
                raise ValueError(f"stale Pits NPC document: {name}")
        else:
            path.write_text(generated)

    machine = ROOT / "content/quests/authored-bindings/m03-25-years-time-machine.json"
    machine_text = (
        json.dumps(qm03_world_admission.machine_document(ROOT), ensure_ascii=False, indent=2) + "\n"
    )
    import questpc_iceberg_approaches
    deaths = ROOT / "content/quests/iceberg-raid-death-objectives.json"
    death_text = json.dumps(questpc_iceberg_approaches.death_objectives(ROOT), indent=2) + "\n"
    if args.check:
        if deaths.read_text() != death_text:
            raise ValueError("stale iceberg raid death objectives")
    else:
        deaths.write_text(death_text)
    if args.check:
        if machine.read_text() != machine_text:
            raise ValueError("stale authored time-machine counterparts")
    else:
        machine.write_text(machine_text)
    text = json.dumps(document(), ensure_ascii=False, indent=2) + "\n"
    if args.check:
        if OUTPUT.read_text() != text:
            raise ValueError("stale shared access callbacks")
    else:
        OUTPUT.write_text(text)


if __name__ == "__main__":
    main()
