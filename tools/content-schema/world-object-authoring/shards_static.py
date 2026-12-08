"""Qualify fixed Marapur quest targets from the official appearance asset."""

from copy import deepcopy
import json

import world_objects

SOURCE = {
    "engine": "official_client",
    "profile": "OTERYN_SHARDS_STATIC_APPEARANCES/v1",
    "source": "content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat",
    "evidence": "https://www.tibiawiki.com.br/index.php?curid=67381&oldid=448231",
}
TIDE_MARKER = 53782
TIDE_MARKER_CATALOGUE = "content/world/objects/objects-12782-12876.json"

FIXED_OBJECTS = {
    53380: "Asura Citadel stone door",
    53532: "bluish Whisper Reed",
    53542: "bluish Tide Veil",
}


def fixed_appearance(identifier, role, appearances, members):
    if identifier not in members or identifier not in appearances:
        raise ValueError(f"missing Shards appearance {identifier} for {role}")
    appearance = appearances[identifier]
    flags = appearance["flags"]
    if not flags.get("flags.unmove") or flags.get("flags.bank") or flags.get("flags.take"):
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


def tide_marker(root, appearances, members):
    key = f"oteryn:world-object.tibia.i{TIDE_MARKER}"
    catalogue = json.loads((root / TIDE_MARKER_CATALOGUE).read_bytes())
    (marker,) = (row for row in catalogue["records"] if row["identity"]["key"] == key)
    appearance = fixed_appearance(TIDE_MARKER, "tide marker", appearances, members)
    if (
        marker["identity"]["family"] != "WorldObject"
        or marker["provenance"]["source_item_id"] != TIDE_MARKER
        or marker["client_projection"]["value"]["appearance_id"] != TIDE_MARKER
        or marker["movable"] != world_objects.known(False)
        or marker["collision"]["blocks_movement"]
        != world_objects.known(bool(appearance["flags"].get("flags.unpass")))
    ):
        raise ValueError("the published Marapur tide marker changed")
    return static_record(TIDE_MARKER, appearance, marker)


def records(appearances, members):
    for identifier, role in FIXED_OBJECTS.items():
        appearance = fixed_appearance(identifier, role, appearances, members)
        definition = world_objects.build_world_object(
            identifier, f"oteryn:item.tibia.i{identifier}", "object",
            {"attrs": {}}, appearance, deepcopy(SOURCE),
        )
        del definition["provenance"]["item_pointer"]
        projectile = bool(appearance["flags"].get("flags.unsight"))
        definition["collision"]["blocks_projectile"] = world_objects.known(projectile)
        definition["provenance"]["fields"]["collision.blocks_projectile"] = ["appearance:flags.unsight"]
        yield static_record(identifier, appearance, definition)
