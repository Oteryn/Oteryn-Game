"""Admit the five storm arrows (53168-53172) as native launcher ammunition.

Attack and required level are the client Cyclopedia capture; hit chance 100, weight and
damage type are Crystal data/items/items.xml and
data/scripts/weapons/scripts/{shatterstorm,firestorm,terrastorm,froststorm,thunderstorm}_arrow.lua
(crystalserver bd77467a), agreeing with TibiaWiki. Each record follows the diamond arrow 35901.
"""

import copy
import json

TEMPLATE = "oteryn:item.tibia.i35901"
# id: (name, attack, required level, element)
ARROWS = {
    53168: ("shatterstorm arrow", 27, 50, "PHYSICAL"),
    53169: ("firestorm arrow", 21, 125, "FIRE"),
    53170: ("terrastorm arrow", 21, 125, "EARTH"),
    53171: ("frost storm arrow", 21, 125, "ICE"),
    53172: ("thunderstorm arrow", 21, 125, "ENERGY"),
}


def _record(template, identifier):
    name, attack, level, element = ARROWS[identifier]
    key = f"oteryn:item.tibia.i{identifier}"
    record = copy.deepcopy(template)
    record["authoring"]["item"] = {"family": "Item", "key": key, "revision": "definition-r1"}
    record["authoring"]["ranged"].update(attack=attack, element=element)
    record["production_binding"]["external_id"] = str(identifier)
    record["production_binding"]["target"]["key"] = key
    record["production_definition"]["production_key"] = key
    semantics = record["semantics"]
    semantics["presentation"]["value"]["name"]["value"] = name
    semantics["use_requirements"]["value"]["min_level"]["value"] = level
    semantics["weapon"]["value"]["attack"]["value"] = attack
    return record


def apply(generated, profile_path, order, canonical):
    profiles = json.loads(generated[profile_path])
    records = {row["production_definition"]["production_key"]: row for row in profiles["records"]}
    if any(f"oteryn:item.tibia.i{identifier}" in records for identifier in ARROWS):
        raise ValueError("STORM_ARROW_ALREADY_ADMITTED")
    profiles["records"] += [_record(records[TEMPLATE], identifier) for identifier in ARROWS]
    profiles["records"].sort(key=order)
    generated[profile_path] = canonical(profiles)
