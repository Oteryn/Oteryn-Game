"""Replay qualified Item Details facts after native profile admission."""

import copy
import json
from collections import Counter

from import_cyclopedia_global import apply_stats, item_id, load_weights

WEIGHT_IDS = (
    43501,
    43502,
    43503,
    43504,
    43860,
    43899,
    43900,
    43946,
    43947,
    44048,
    44727,
    44728,
    50255,
)
WEIGHT_FACTS = "tools/content-schema/native-gameplay/item-detail-weight-facts.json"
# Global Cyclopedia captures the defence increase announced in news 8833.
# Admit the reviewed equipment cohort's base defence only.
GLOBAL_SHIELD_DEFENCE_IDS = (
    3417, 3422, 3423, 3427, 3437, 3438, 3444, 3445, 8076, 8090, 9372,
    9377, 9380, 9401, 11688, 11691, 14769, 16107, 16116, 17810, 20088,
    20089, 20090, 21401, 22755, 22758, 27650, 28721, 28722, 29420,
    29426, 29430, 29431, 34153, 34154, 36656, 36672, 36673, 40594,
    52355, 52356, 52357, 52649,
)
GLOBAL_MODIFIER_PROMOTIONS = (
    "docs/agents/evidence/OTV2-20261002-item-mantra-bond-promotion-v1.json"
)


def item_key(identifier):
    return f"oteryn:item.tibia.i{identifier}"


def known(value):
    return {"state": "KNOWN", "value": value}


def selected_modifier_vectors(root):
    from lower_elemental_magic_modifier_packet import native_order
    from lower_mantra_bond_modifier_packet import whole_vector

    # The existing Global promotion supplies the whole vectors for sanguine
    # trousers and ethereal coned hat. Crystal has 10 for the hat, Global has 12.
    packet = json.loads((root / GLOBAL_MODIFIER_PROMOTIONS).read_bytes())
    keys = {item_key(50146), item_key(50188)}
    vectors = {
        row["item_key"]: row["typed_value"]["value"]
        for row in packet["promotions"]
        if row["item_key"] in keys and row["field_path"] == "skill_modifiers.modifiers"
    }
    if vectors.keys() != keys:
        raise ValueError("ITEM_DETAILS_MISSING_GLOBAL_MODIFIER_VECTOR")

    # Crystal 201189f871d23597b82caf88fd611454a2ddefb8, data/items/items.xml.
    # Soulgarb's explicit server value is 19. The Global promotion records 17.
    order = native_order()
    for identifier, fields in (
        (50254, {"mantra": ["19"], "attrib": ["magic level +2, fist fighting +4"]}),
        (50269, {"mantra": ["3"], "attrib": ["fist fighting +1"]}),
    ):
        vector = whole_vector(fields, order)
        if vector is None:
            raise ValueError(
                f"ITEM_DETAILS_INVALID_CRYSTAL_MODIFIER_VECTOR:{identifier}"
            )
        vectors[item_key(identifier)] = vector["value"]
    return vectors


def qualified_weights(root):
    captured_weights = load_weights(root)
    return {identifier: captured_weights[identifier] for identifier in WEIGHT_IDS}


def load_weight_facts(root, generated):
    raw = generated.get(WEIGHT_FACTS)
    if raw is None:
        raw = (root / WEIGHT_FACTS).read_bytes()
    weights = qualified_weights(root)
    if json.loads(raw) != {
        str(identifier): value for identifier, value in weights.items()
    }:
        raise ValueError("ITEM_DETAILS_WEIGHT_FACTS_DRIFT")
    return weights


def apply_weight(record, identifier, weights):
    # These donor overlays can encode the loader's default zero as weight.
    # Canary's Galthen capture instead carries 1280.00 oz for Item 50255.
    value = weights[identifier]
    donor_weight = 128_000 if identifier == 50255 else 0
    physical = record["semantics"]["physical"]["value"]
    if value <= 0 or physical["weight"] not in (known(donor_weight), known(value)):
        raise ValueError(f"ITEM_DETAILS_WEIGHT_SOURCE_CONFLICT:{identifier}")
    physical["weight"] = known(value)


def apply_capture_stats(profiles, capture):
    counts = Counter()
    for record in profiles["records"]:
        identity = record["production_binding"]["target"]
        if identity["key"] != record["production_definition"]["production_key"]:
            raise ValueError("ITEM_DETAILS_PRODUCTION_IDENTITY")
        if row := capture.get(item_id(identity)):
            apply_stats(record, row["basic"], counts)


def apply_global_shield_defence(profiles, capture):
    records = {
        row["production_definition"]["production_key"]: row
        for row in profiles["records"]
    }
    hand_kinds = (known("SHIELD"), known("SPELLBOOK"))
    for identifier in GLOBAL_SHIELD_DEFENCE_IDS:
        key = item_key(identifier)
        record = records[key]
        weapon = record["semantics"]["weapon"].get("value", {})
        if (
            record["production_binding"]["target"]["key"] != key
            or weapon.get("weapon_type") not in hand_kinds
            or weapon.get("defense", {}).get("state") != "KNOWN"
        ):
            raise ValueError(f"GLOBAL_SHIELD_DEFENCE_PROFILE:{identifier}")
        defence = capture[identifier]["basic"]["Defence"]
        weapon["defense"] = known(int(defence.split()[0]))


def apply_elemental_bonds(root, *providers):
    from lower_elemental_magic_modifier_packet import native_order

    bonds = {}
    for path in (root / "content/items/definitions").glob("items-*.json"):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            identity = definition["identity"]
            modifiers = definition.get("semantics", {}).get("skill_modifiers", {})
            vector = modifiers.get("value", {}).get("modifiers", {}).get("value", [])
            for fact in vector:
                if fact["kind"] != "ELEMENTAL_BOND" or fact["parameter"]["state"] != "KNOWN":
                    continue
                key = (identity["key"], identity["revision"])
                if key in bonds:
                    raise ValueError(f"ITEM_DETAILS_DUPLICATE_BOND:{key[0]}")
                bonds[key] = fact

    order = native_order(root)
    for provider in providers:
        for record in provider["records"]:
            identity = record["production_binding"]["target"]
            key = (identity["key"], identity["revision"])
            fact = bonds.get(key)
            if fact is None:
                continue
            semantics = record["semantics"]
            modifiers = semantics.get("skill_modifiers", {"state": "UNKNOWN"})
            vector = modifiers.get("value", {}).get(
                "modifiers", {"state": modifiers["state"]}
            )
            if vector["state"] not in ("KNOWN", "UNKNOWN"):
                raise ValueError(f"ITEM_DETAILS_BOND_VECTOR_CONFLICT:{key[0]}")
            values = vector.get("value", [])
            existing = [value for value in values if value["kind"] == "ELEMENTAL_BOND"]
            if existing:
                if len(existing) != 1 or existing[0]["parameter"] != fact["parameter"]:
                    raise ValueError(f"ITEM_DETAILS_BOND_CONFLICT:{key[0]}")
                continue
            completed = sorted(
                [*values, copy.deepcopy(fact)], key=lambda value: order[value["kind"]]
            )
            semantics["skill_modifiers"] = known({"modifiers": known(completed)})


def apply(root, profiles, weights):
    records = {
        row["production_definition"]["production_key"]: row
        for row in profiles["records"]
    }
    for identifier in weights:
        apply_weight(records[item_key(identifier)], identifier, weights)

    for key, modifiers in selected_modifier_vectors(root).items():
        semantics = records[key]["semantics"]
        selected = known({"modifiers": known(modifiers)})
        if semantics["skill_modifiers"] not in ({"state": "UNKNOWN"}, selected):
            raise ValueError(f"ITEM_DETAILS_MODIFIER_SOURCE_CONFLICT:{key}")
        semantics["skill_modifiers"] = selected
