"""Qualify fixed Marapur research targets from the official appearance asset."""

from copy import deepcopy

import world_objects

SOURCE = {
    "engine": "official_client",
    "profile": "OTERYN_SHARDS_STATIC_APPEARANCES/v1",
    "source": "content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat",
    "evidence": "https://www.tibiawiki.com.br/index.php?curid=67381&oldid=448231",
}
RESEARCH_OBJECTS = {
    53532: "bluish Whisper Reed",
    53542: "bluish Tide Veil",
}


def records(appearances, members):
    for identifier, role in RESEARCH_OBJECTS.items():
        if identifier not in members or identifier not in appearances:
            raise ValueError(f"missing Shards appearance {identifier} for {role}")
        appearance = appearances[identifier]
        flags = appearance["flags"]
        if not flags.get("flags.unmove") or flags.get("flags.bank") or flags.get("flags.take"):
            raise ValueError(f"Shards source {role} must be a fixed world object")
        definition = world_objects.build_world_object(
            identifier, f"oteryn:item.tibia.i{identifier}", "object",
            {"attrs": {}}, appearance, deepcopy(SOURCE),
        )
        del definition["provenance"]["item_pointer"]
        projectile = bool(flags.get("flags.unsight"))
        definition["collision"]["blocks_projectile"] = world_objects.known(projectile)
        definition["provenance"]["fields"]["collision.blocks_projectile"] = ["appearance:flags.unsight"]
        yield {
            "source_item_id": identifier,
            "identity": definition["identity"],
            "policy": {
                "ground": False, "ground_speed": 0, "block_solid": bool(flags.get("flags.unpass")),
                "block_projectile": projectile, "movable": False, "pickupable": False,
                "dynamic_kind": None,
            },
            "catalogue_record": definition,
        }
