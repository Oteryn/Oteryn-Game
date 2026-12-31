"""Generate the native profiles of the map campfires and other fields that damage a player on step-in."""
from __future__ import annotations

import argparse
import copy
import json
from pathlib import Path

import inventory_grant_sources as grants
from inventory_grant_profiles import PREFIX, ROOT
from native_profile_composition import encode_native_profile

native = grants.native
CAPTURE = "tools/content-schema/native-gameplay/campfire-item-profiles.json"
# The Canary recipe selects the measured Global damage of each campfire
# (crates/gameplay/content/src/content/field_condition.rs).
FIELDS = "tools/content-schema/spell-authoring/samples/native-field-profiles.json"
MAP_CAPTURE = "tools/content-schema/native-gameplay/map-field-item-profiles.json"
MAP_SCHEMA = "OTERYN_NATIVE_MAP_FIELD_PROFILES/v1"
# Wiki BR Searing Fire rev 348195: 300 immediately, no Burning. Crystal 201189f8
# items.xml:4428,4441,20697,46055,46075 and src/lua/creature/movement.cpp:548.
MAP_IDS = frozenset({2137, 2138, 7465, 7466, 23366, 23368})
SCHEMA = "OTERYN_NATIVE_CAMPFIRE_PROFILES/v1"
IDS = frozenset({1998, 1999, 2000})


def is_map_field(row):
    attributes = row["attributes"]
    return (row["admission"] == {"legal_destinations": ["Ground"], "materializable": True,
                                 "stack_class": "NonStackable"}
            and row["semantics"]["classification"]["value"]["item_type"] == native.K("MAGIC_FIELD")
            and attributes["field_condition"] is not None
            and attributes["blocks_movement"] is False
            and attributes["blocks_projectile"] is False)


def capture(root, crystal_xml, appearances, *, map_fields=False):
    ids = MAP_IDS if map_fields else IDS
    crystal = grants.read_pinned(crystal_xml, grants.CRYSTAL_XML_SHA)
    dat = grants.read_pinned(appearances, grants.CRYSTAL_APPEARANCE_SHA)
    bindings = native.binding_index((root / "imports/crystalserver/bindings/items.json").read_bytes())
    fields = {row["source"]["server_item_id"]: row
              for row in json.loads((root / FIELDS).read_bytes())["profiles"]
              if row["source"]["server"] == "canary"}
    xml = native.xml_index(crystal)
    objects = native.engine_items.load_appearance_objects(dat)
    physical = {entry["server_item_id"]: entry for entry in native.policies(dat, crystal, ids)}
    records = []
    for item in sorted(ids):
        binding = bindings[str(item)]
        if binding["disposition"] != "EXACT" or binding["target"]["key"] != f"{PREFIX}{item}":
            raise ValueError(f"Map field has no exact binding: {item}")
        row = native.profile(item, xml[item], objects[item], physical[item], bindings, fields[item])
        if item in (2137, 2138):
            # Fixed bundle contacts have no durable clock. Keep the repeating
            # 2137 -> 2138 -> 2140 -> 2137 chain in crystal-item-decay-source.json.
            # native_world_items.rs:501 rejects cyclic schedules.
            row["semantics"]["temporal"] = copy.deepcopy(native.NA)
        row.update(production_binding=copy.deepcopy(binding), production_binding_qualification=None,
                   production_definition={"family": "Item", "production_key": binding["target"]["key"],
                                          "revision_ref": binding["target"]["revision"]})
        if not is_map_field(row):
            raise ValueError(f"Map field has incompatible field facts: {item}")
        records.append(row)
    return {"schema": MAP_SCHEMA if map_fields else SCHEMA, "source_revision": grants.CRYSTAL, "sources": {
        "data/items/items.xml": grants.CRYSTAL_XML_SHA,
        "data/items/appearances.dat": grants.CRYSTAL_APPEARANCE_SHA,
    }, "records": records}


def admit(root, document, order):
    _admit(root, document, order, CAPTURE, SCHEMA, IDS)


def admit_map_fields(root, document, order):
    _admit(root, document, order, MAP_CAPTURE, MAP_SCHEMA, MAP_IDS)


def _admit(root, document, order, path, schema, ids):
    packet = json.loads((root / path).read_bytes())
    records = packet["records"]
    keys = {row["production_definition"]["production_key"] for row in records}
    if (packet["schema"] != schema or packet["source_revision"] != grants.CRYSTAL
            or keys != {f"{PREFIX}{item}" for item in ids} or len(records) != len(ids)
            or not all(is_map_field(row) for row in records)):
        raise ValueError("Map field source capture disagreement")
    if keys & {row["production_definition"]["production_key"] for row in document["records"]}:
        raise ValueError("Map field conflicts with an existing provider")
    document["records"].extend(records)
    document["records"].sort(key=order)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--crystal-xml", type=Path, required=True)
    parser.add_argument("--appearances", type=Path, required=True)
    parser.add_argument("--map-fields", action="store_true")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = ROOT / (MAP_CAPTURE if args.map_fields else CAPTURE)
    expected = encode_native_profile(capture(ROOT, args.crystal_xml, args.appearances, map_fields=args.map_fields))
    if args.check:
        if output.read_bytes() != expected:
            raise SystemExit("Map field source capture is stale")
    else:
        output.write_bytes(expected)


if __name__ == "__main__":
    main()
