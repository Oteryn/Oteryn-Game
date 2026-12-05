"""Qualify the Golden Belt and Gilded Bell for existing portable item custody."""

import hashlib
import json

from itemcap_portable_profiles import BINDINGS, definitions, profile, source
from quest_reward_item_semantics import CLIENT, CLIENT_BYTES, CLIENT_SHA

PACKET = "tools/content-schema/native-gameplay/radiant-loot-custody-source.json"
CRYSTAL = {
    "path": "data/items/items.xml",
    "revision": "00ce02a57ca5a12e48f32a3476e37471167e4c3f",
    "sha256": "13a8773e34085daad1a716465c0510060d1f2255c4bc69995fd160c8b4afcece",
}
IDS = (54359, 54362)
CATEGORY = {"primary": "Creature Products"}


def records(root):
    packet = json.loads((root / PACKET).read_bytes())
    rows = packet["items"]
    if (
        packet["schema"] != "OTERYN_RADIANT_LOOT_CUSTODY_SOURCE/v1"
        or packet["crystal"] != CRYSTAL
        or packet["appearances_sha256"] != CLIENT_SHA
        or tuple(row["id"] for row in rows) != IDS
    ):
        raise ValueError("RADIANT_LOOT_SOURCE_PIN")

    appearances = (root / CLIENT).read_bytes()
    if (
        len(appearances) != CLIENT_BYTES
        or hashlib.sha256(appearances).hexdigest() != CLIENT_SHA
    ):
        raise ValueError("RADIANT_LOOT_APPEARANCES_PIN")
    objects = source.engine_items.load_appearance_objects(appearances)
    bindings = source.binding_index((root / BINDINGS).read_bytes())
    keys = {f"oteryn:item.tibia.i{item}" for item in IDS}
    canonical = {row["identity"]["key"]: row for row in definitions(root, keys)}
    taxonomy = {
        row["target"]["key"]: row["source_taxonomy"]
        for row in json.loads(
            (root / "content/items/taxonomy/items.json").read_bytes()
        )["records"]
        if row["target"]["key"] in keys
    }
    placed_ids = {
        row["source_item_id"]
        for row in json.loads(
            (root / "content/world/placements/index.json").read_bytes()
        )["palette"]
    }

    qualified = []
    for row in rows:
        number = row["id"]
        key = f"oteryn:item.tibia.i{number}"
        binding = bindings[str(number)]
        definition = canonical[key]
        flags = objects[number]["flags"]
        weight = row["weight"]
        if (
            binding["source_revision"] != CRYSTAL["revision"]
            or row["primarytype"] != "creature products"
            or taxonomy[key] != CATEGORY
            or flags.get("market.category") != 24
            or flags.get("market.trade_as_object_id") != number
            or type(weight) is not int
            or weight <= 0
            or definition["semantics"]["physical"]["value"]["weight"]
            != source.K(weight)
            or not definition["materializable"]
        ):
            raise ValueError(f"RADIANT_LOOT_CUSTODY_FACTS:{key}")
        # A visual Use flag is not an action binding. Only portable custody is qualified.
        record, reason = profile(
            definition,
            flags,
            binding,
            {"weight": str(weight)},
            None,
            routed=number in placed_ids,
            protected=None,
        )
        if reason or record is None:
            raise ValueError(f"RADIANT_LOOT_CUSTODY_REFUSED:{key}:{reason}")
        record["authoring"]["taxonomy"] = taxonomy[key]
        qualified.append(record)
    return qualified
