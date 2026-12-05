"""Qualify ordinary Radiant drops for existing portable item custody."""

import hashlib
import json

from house_decoration_actions import PROFILES as HOUSE_PROFILES
from house_decoration_actions import apply_top_order
from itemcap_portable_profiles import BINDINGS, definitions, profile, source
from quest_reward_item_semantics import CLIENT, CLIENT_BYTES, CLIENT_SHA
from summer_corpse_items import LOOT_IDS, UTILITY_IDS

PACKET = "tools/content-schema/native-gameplay/radiant-loot-custody-source.json"
CRYSTAL = {
    "path": "data/items/items.xml",
    "revision": "00ce02a57ca5a12e48f32a3476e37471167e4c3f",
    "sha256": "13a8773e34085daad1a716465c0510060d1f2255c4bc69995fd160c8b4afcece",
}
BLANK_SCROLL = 51442
UTILITY_BINDING_REVISION = "ff7ede593c69d4c658b382c97443e8155926924a"
UTILITY_CATEGORIES = {
    BLANK_SCROLL: ("documents and papers", "Documents and Papers"),
    51443: (None, "Others"),
}
PRODUCTS = {54355, 54356, 54357, 54358, 54359, 54360, 54362}
IDS = tuple(sorted(PRODUCTS | UTILITY_IDS))


def records(root):
    packet = json.loads((root / PACKET).read_bytes())
    rows = packet["items"]
    if (
        packet["schema"] != "OTERYN_RADIANT_LOOT_CUSTODY_SOURCE/v1"
        or packet["crystal"] != CRYSTAL
        or packet["appearances_sha256"] != CLIENT_SHA
        or tuple(row["id"] for row in rows) != IDS
        or not PRODUCTS <= LOOT_IDS
        or set(UTILITY_CATEGORIES) != UTILITY_IDS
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
        utility = number in UTILITY_IDS
        xml_type, primary = UTILITY_CATEGORIES.get(
            number, ("creature products", "Creature Products")
        )
        expected_revision = UTILITY_BINDING_REVISION if utility else CRYSTAL["revision"]
        expected_market = 9 if utility else 24
        expected_stack = "NonStackable" if number == BLANK_SCROLL else "StackCapable"
        if (
            binding["source_revision"] != expected_revision
            or row["primarytype"] != xml_type
            or taxonomy[key] != {"primary": primary}
            or flags.get("market.category") != expected_market
            or flags.get("market.trade_as_object_id") != number
            or type(weight) is not int
            or weight <= 0
            or definition["semantics"]["physical"]["value"]["weight"]
            != source.K(weight)
            or definition["stack_class"] != expected_stack
            or not definition["materializable"]
        ):
            raise ValueError(f"RADIANT_LOOT_CUSTODY_FACTS:{key}")
        if number == BLANK_SCROLL:
            # Summer's existing utility policy keeps blank scrolls nonstackable.
            # The client appearance is cumulative, but it does not own this stack policy.
            flags = {**flags, "flags.cumulative": False}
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
    apply_top_order(qualified, json.loads((root / HOUSE_PROFILES).read_bytes()))
    return qualified
