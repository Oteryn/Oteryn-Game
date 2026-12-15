"""Materialize the three Cook quest tools from retained client and own-title weight facts."""
from decimal import Decimal
import hashlib
import json
from pathlib import Path

import authored_static_item_constructors as static

QUEST = "oteryn:quest.authored.20_years_a_cook_quest"
TITLE = "20 Years a Cook Quest"
IDS = {
    44525: ("fryclops axe","Fryclops Axe","Fryclops Axe",1047591),
    44527: ("spirit container","Spirit Container (Ratha-Empty)","Spirit Container (Ratha-Empty)",1047595),
    44528: ("spirit container","Spirit Container (Ratha-Full)","Spirit Container (Ratha-Empty)",1046764),
}
ITEM_FACTS = "imports/tibiawiki/facts/items-stats.json"

def known(value):
    return {"state":"KNOWN","value":value}

def field(value):
    return known(value) if value is not None else {"state":"UNKNOWN"}

def build(root, clean_definitions):
    appearances, bindings, _ = static.facts(root)
    wiki = json.loads((root/ITEM_FACTS).read_bytes())
    definition_keys = {row["identity"]["key"] for row in clean_definitions}
    if any(r["external_id"] in set(map(str, IDS)) for r in bindings):
        raise ValueError("A Cook tool is already owned by a Crystal binding")
    recipes = static.quest_definitions(root)[QUEST]["provenance"]
    role = []
    fresh = []
    for identity, (appearance_name,wiki_title,receipt_role,revision) in IDS.items():
        key=f"oteryn:item.tibia.i{identity}"
        app=appearances[identity]
        flags=app["flags"]
        if (app["name"]!=appearance_name
                or not all(flags.get("flags."+f) for f in ("take","usable","multiuse"))
                or any(flags.get("flags."+f) for f in ("unmove","cumulative","container","wearout"))):
            raise ValueError(f"Cook tool client facts differ for {key}")
        # The Cook tools' wiki records carry canonical keys (source_relocations.WIKI_REKEYS).
        observations = [row for row in wiki["records"][key]["observations"]
                        if row["wiki_title"]==wiki_title and row["revision_id"]==revision]
        if len(observations)!=1:
            raise ValueError(f"Expected exactly one Cook wiki physical observation for {key}")
        weight = int(Decimal(observations[0]["fields"]["weight"])*100)
        identity_row = {"family":"Item","key":key,"revision":"definition-r1"}
        declaration = {
            "client_projection":"ClientSafe",
            "identity":identity_row,
            "kind":"Item",
            "materializable":True,
            "stack_class":"NonStackable",
            "semantics": {
                "charges":{"state":"NOT_APPLICABLE"},
                "container":{"state":"NOT_APPLICABLE"},
                "temporal":{"state":"NOT_APPLICABLE"},
                "physical":known({"movable":known(True),"pickupable":known(True),"weight":known(weight)}),
                "presentation":known({"name":known(appearance_name),"description":field(app.get("description"))}),
                "stack":known({"stackable":known(False),"stack_max":{"state":"NOT_APPLICABLE"}}),
            },
        }
        for group in (
            "classification", "equipment", "fluid", "imbuement", "protection",
            "readable_writeable", "skill_modifiers", "trade_restrictions", "use_transform", "weapon",
        ):
            declaration["semantics"][group] = {"state": "UNKNOWN"}
        if key in definition_keys and clean_definitions[next(
            i for i,row in enumerate(clean_definitions) if row["identity"]["key"]==key
        )] != declaration:
            raise ValueError(f"Canonical Cook tool is already declared with another body: {key}")
        fresh.append(declaration)
        role.append({"item":key,"quest":QUEST,"recipe_title":TITLE,"role":receipt_role,"weight":weight})
    intent = {
        "schema":"OTERYN_AUTHORED_STATIC_ITEM_CONSTRUCTORS/v1",
        "basis":"CHOSEN_OTERYN_APPROXIMATION",
        "recipes":recipes,
        "constructors":role,
    }
    return fresh,intent

def extend_references(records, root):
    fresh, _ = build(root, records)
    existing = {row["identity"]["key"] for row in records}
    records.extend(row for row in fresh if row["identity"]["key"] not in existing)
