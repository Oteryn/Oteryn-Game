"""Qualify fixed Marapur quest targets from the official appearance asset."""

import json
from copy import deepcopy

import world_objects

SOURCE = {
    "engine": "official_client",
    "profile": "OTERYN_SHARDS_STATIC_APPEARANCES/v1",
    "source": "content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat",
    "evidence": "https://www.tibiawiki.com.br/index.php?curid=67381&oldid=448231",
}
TIDE_MARKER = 53782
PUBLISHED_CATALOGUES = {
    "content/world/objects/objects-00000-00499.json": {
        1722: "Timira water sparkle",
        1723: "Timira water sparkle",
    },
    "content/world/objects/objects-11500-11999.json": {
        38644: "Dawnfire Blossoms",
        38648: "Frost Flowers",
        38850: "Midnight Flowers",
        39140: "Coral Vow Flower",
        39146: "Blessed Pond",
    },
    "content/world/objects/objects-12000-12499.json": {
        39570: "Lit Stony Face",
    },
    "content/world/objects/objects-12782-12876.json": {
        53514: "Crystal Apparatus",
        TIDE_MARKER: "tide marker",
        54515: "Crystal Plinth",
    },
}

SEAL_PLATE = 54637
SEAL_RUNES = {
    54572: "Mark of the Veiled Night",
    54573: "Sigil of the Silent Moon",
    54574: "Silverflow Rune",
    54575: "Fallen Star Glyph",
}

FIXED_OBJECTS = {
    53380: "Asura Citadel stone door",
    53532: "bluish Whisper Reed",
    53542: "bluish Tide Veil",
    53747: "Large Crystal Apparatus",
    54481: "red crystal",
    54613: "sealed laboratory door",
    54626: "turquoise crystal",
    54627: "violet crystal",
}


def fixed_appearance(identifier, role, appearances, members):
    if identifier not in members or identifier not in appearances:
        raise ValueError(f"missing Shards appearance {identifier} for {role}")
    appearance = appearances[identifier]
    flags = appearance["flags"]
    if (
        not flags.get("flags.unmove")
        or flags.get("flags.bank")
        or flags.get("flags.take")
    ):
        raise ValueError(f"Shards source {role} must be a fixed world object")
    return appearance


def static_record(identifier, appearance, definition):
    flags = appearance["flags"]
    return {
        "source_item_id": identifier,
        "identity": definition["identity"],
        "policy": {
            "ground": False,
            "ground_speed": 0,
            "block_solid": bool(flags.get("flags.unpass")),
            "block_projectile": bool(flags.get("flags.unsight")),
            "movable": False,
            "pickupable": False,
            "dynamic_kind": None,
        },
        "catalogue_record": definition,
    }


def published_records(root, appearances, members):
    for path, objects in PUBLISHED_CATALOGUES.items():
        catalogue = json.loads((root / path).read_bytes())
        by_key = {row["identity"]["key"]: row for row in catalogue["records"]}
        for identifier, role in objects.items():
            definition = by_key[f"oteryn:world-object.tibia.i{identifier}"]
            appearance = fixed_appearance(identifier, role, appearances, members)
            if (
                definition["identity"]["family"] != "WorldObject"
                or definition["provenance"]["source_item_id"] != identifier
                or definition["client_projection"]["value"]["appearance_id"]
                != identifier
                or definition["movable"] != world_objects.known(False)
                or definition["collision"]["blocks_movement"]
                != world_objects.known(bool(appearance["flags"].get("flags.unpass")))
            ):
                raise ValueError(f"published Marapur {role} changed")
            yield static_record(identifier, appearance, definition)


def fixed_record(identifier, role, appearances, members, source):
    appearance = fixed_appearance(identifier, role, appearances, members)
    definition = world_objects.build_world_object(
        identifier,
        f"oteryn:item.tibia.i{identifier}",
        "object",
        {"attrs": {}},
        appearance,
        deepcopy(source),
    )
    del definition["provenance"]["item_pointer"]
    projectile = bool(appearance["flags"].get("flags.unsight"))
    definition["collision"]["blocks_projectile"] = world_objects.known(projectile)
    definition["provenance"]["fields"]["collision.blocks_projectile"] = [
        "appearance:flags.unsight"
    ]
    return static_record(identifier, appearance, definition)


def records(appearances, members):
    for identifier, role in (FIXED_OBJECTS | SEAL_RUNES).items():
        yield fixed_record(identifier, role, appearances, members, SOURCE)


def fixed_ground(identifier, role, speed, appearances, members, source):
    flags = appearances[identifier]["flags"]
    if (
        identifier not in members
        or not flags.get("flags.bank")
        or not flags.get("flags.unmove")
        or flags.get("flags.unpass")
        or flags.get("flags.take")
        or flags.get("bank.waypoints") != speed
    ):
        raise ValueError(f"{role} must be walkable fixed ground at speed {speed}")
    definition = world_objects.build_terrain(
        identifier,
        f"oteryn:item.tibia.i{identifier}",
        "ground",
        {"attrs": {}},
        appearances[identifier],
        deepcopy(source),
    )
    del definition["provenance"]["item_pointer"]
    definition["blocks_projectile"] = world_objects.known(
        bool(flags.get("flags.unsight"))
    )
    definition["provenance"]["fields"]["blocks_projectile"] = [
        "appearance:flags.unsight"
    ]
    record = static_record(identifier, appearances[identifier], definition)
    record["policy"].update(ground=True, ground_speed=speed)
    return record


def seal_plate(appearances, members):
    return fixed_ground(
        SEAL_PLATE, "the Citadel seal plate", 150, appearances, members, SOURCE
    )
