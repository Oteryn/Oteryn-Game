"""Publish fixed 20 Years a Cook scenery from the pinned client."""

import world_objects

SOURCE = {
    "engine": "official_client",
    "profile": "OTERYN_COOK_STATIC_APPEARANCES/v1",
    "source": "content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat",
}
# The rope and basket are the leftmost and southeast components of the
# Fields of Glory catapult. The dust is projected only while Ratha sheds it.
EARLY_IDS = (
    44410,
    44411,
    44412,
    44413,
    44415,
    44416,
    44422,
    44425,
    44562,
    44563,
    44598,
)

CONTROLLER_IDS = (44719, 44720)


def records(appearances, members, identifiers=EARLY_IDS + CONTROLLER_IDS):
    for identifier in identifiers:
        if identifier not in members or identifier not in appearances:
            raise ValueError(f"missing Cook appearance {identifier}")
        appearance = appearances[identifier]
        flags = appearance["flags"]
        if not flags.get("flags.unmove") or flags.get("flags.bank"):
            raise ValueError(
                f"Cook fixture is not a static object {identifier} {flags}"
            )
        built = world_objects.build_world_object(
            identifier,
            f"oteryn:item.tibia.i{identifier}",
            "object",
            {"attrs": {}},
            appearance,
            SOURCE,
        )
        del built["provenance"]["item_pointer"]
        built["provenance"]["source"]["evidence"] = (
            "https://www.tibiawiki.com.br/index.php?curid=61193&oldid=445567"
        )
        fields = built["provenance"]["fields"]
        projectile = bool(flags.get("flags.unsight"))
        built["collision"]["blocks_projectile"] = world_objects.known(projectile)
        fields["collision.blocks_projectile"] = ["appearance:flags.unsight"]
        yield {
            "source_item_id": identifier,
            "identity": built["identity"],
            "policy": {
                "ground": False,
                "ground_speed": 0,
                "block_solid": bool(flags.get("flags.unpass")),
                "block_projectile": projectile,
                "movable": False,
                "pickupable": False,
                "dynamic_kind": None,
            },
            "catalogue_record": built,
        }
