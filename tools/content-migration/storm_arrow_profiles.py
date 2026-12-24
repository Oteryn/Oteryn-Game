"""Admit the five storm arrows (53168-53172) as native launcher ammunition.

Attack, required level and weight are the client Cyclopedia capture
(docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl). The arrow ammunition
type and maximum hit chance 100 are Crystal (crystalserver bd77467a)
data/scripts/weapons/scripts/{shatterstorm,firestorm,terrastorm,froststorm,thunderstorm}_arrow.lua
and data/items/items.xml, which has no row for 53171. Each record follows the diamond
arrow 35901. The area and the element of a storm shot are rules of the Rust shot owner,
so the item is plain physical ammunition without an elemental part.

Crystal gives the arrows no equip moveevent, only the weapon script level, as it does for
the diamond arrow: anyone may put them in the ammunition slot, and the required level
applies to the shot.
"""

import copy
import json

TEMPLATE = "oteryn:item.tibia.i35901"
# id: (name, attack, required level)
ARROWS = {
    53168: ("shatterstorm arrow", 27, 50),
    53169: ("firestorm arrow", 21, 125),
    53170: ("terrastorm arrow", 21, 125),
    53171: ("froststorm arrow", 21, 125),
    53172: ("thunderstorm arrow", 21, 125),
}


def _record(template, identifier):
    name, attack, level = ARROWS[identifier]
    key = f"oteryn:item.tibia.i{identifier}"
    record = copy.deepcopy(template)
    record["authoring"]["item"] = {
        "family": "Item",
        "key": f"candidate:item/{identifier}",
        "revision": record["authoring"]["item"]["revision"],
    }
    record["authoring"]["ranged"].update(
        ammunition="ARROW",
        attack=attack,
        element="PHYSICAL",
        elemental_attack=0,
        hit_chance=0,
        max_hit_chance=100,
    )
    record["production_binding"]["external_id"] = str(identifier)
    record["production_binding"]["target"]["key"] = key
    record["production_definition"]["production_key"] = key
    semantics = record["semantics"]
    semantics["presentation"]["value"]["name"]["value"] = name
    semantics["use_requirements"]["value"]["min_level"]["value"] = level
    semantics["weapon"]["value"]["attack"]["value"] = attack
    [pattern] = semantics["equipment"]["value"]["patterns"]["value"]
    pattern["level"] = {"state": "KNOWN", "value": 0}
    pattern["vocations"] = {"state": "KNOWN", "value": []}
    return record


def apply(generated, profile_path, order, canonical):
    profiles = json.loads(generated[profile_path])
    records = {
        row["production_definition"]["production_key"]: row
        for row in profiles["records"]
    }
    if any(f"oteryn:item.tibia.i{identifier}" in records for identifier in ARROWS):
        raise ValueError("STORM_ARROW_ALREADY_ADMITTED")
    profiles["records"] += [
        _record(records[TEMPLATE], identifier) for identifier in ARROWS
    ]
    profiles["records"].sort(key=order)
    generated[profile_path] = canonical(profiles)
