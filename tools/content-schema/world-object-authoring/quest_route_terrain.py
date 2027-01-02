"""Rebuild the quest ground and border from their admitted client appearances."""

import json
from functools import lru_cache

import activity_static
import world_objects

SHARD = "content/world/terrain/terrain-09472-09473.json"
PROFILE = "OTERYN_OFFICIAL_CLIENT_QUEST_ROUTE_TERRAIN/v1"
KINDS = {32689: "ground", 42676: "border"}


@lru_cache(maxsize=2)
def output(root=activity_static.ROOT):
    appearances, members = activity_static.official_appearances(root)
    directory = root / "imports/official/appearance-membership"
    admitted = json.loads((directory / "admitted.json").read_bytes())
    version = next(row for row in admitted["files"] if row["label"] == "client-15.30")
    manifest = json.loads((directory / version["manifest"]).read_bytes())
    source = {
        "engine": "official_client",
        "publisher": "CipSoft",
        "product": "Tibia-client",
        "revision": activity_static.OFFICIAL_SHA,
        "profile": PROFILE,
        "client_version": "15.30",
        "artifact": f"content/assets/files/appearances-{activity_static.OFFICIAL_SHA}.dat",
        "membership_manifest_sha256": version["manifest_sha256"],
        "membership_entries_sha256": manifest["entries_sha256"],
    }
    bindings = json.loads(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )
    bound = {int(row["external_id"]) for row in bindings["bindings"]}
    if set(KINDS) & bound != {32689}:
        raise ValueError("quest route Item bindings changed")
    records = []
    for identifier, kind in KINDS.items():
        if identifier not in members:
            raise ValueError(f"unadmitted quest appearance {identifier}")
        record = world_objects.build_terrain(
            identifier,
            f"oteryn:item.tibia.i{identifier}",
            kind,
            None,
            appearances[identifier],
            source,
        )
        if record["kind"] != world_objects.known(kind):
            raise ValueError(f"quest route terrain kind changed for {identifier}")
        if identifier not in bound:
            del record["provenance"]["item_pointer"]
        records.append(record)
    return activity_static.encode({"family": "Terrain", "records": records})
