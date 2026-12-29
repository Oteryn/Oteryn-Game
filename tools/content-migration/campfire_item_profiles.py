"""Generate the native profiles of the map campfires, whose field burns a player on step-in."""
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


def capture(root, crystal_xml, appearances):
    crystal = grants.read_pinned(crystal_xml, grants.CRYSTAL_XML_SHA)
    dat = grants.read_pinned(appearances, grants.CRYSTAL_APPEARANCE_SHA)
    bindings = native.binding_index((root / "imports/crystalserver/bindings/items.json").read_bytes())
    fields = {row["source"]["server_item_id"]: row
              for row in json.loads((root / FIELDS).read_bytes())["profiles"]
              if row["source"]["server"] == "canary"}
    xml = native.xml_index(crystal)
    objects = native.engine_items.load_appearance_objects(dat)
    physical = {entry["server_item_id"]: entry for entry in native.policies(dat, crystal, IDS)}
    records = []
    for item in sorted(IDS):
        binding = bindings[str(item)]
        if binding["disposition"] != "EXACT" or binding["target"]["key"] != f"{PREFIX}{item}":
            raise ValueError(f"Campfire has no exact binding: {item}")
        row = native.profile(item, xml[item], objects[item], physical[item], bindings, fields[item])
        row.update(production_binding=copy.deepcopy(binding), production_binding_qualification=None,
                   production_definition={"family": "Item", "production_key": binding["target"]["key"],
                                          "revision_ref": binding["target"]["revision"]})
        if not is_map_field(row):
            raise ValueError(f"Campfire has incompatible field facts: {item}")
        records.append(row)
    return {"schema": SCHEMA, "source_revision": grants.CRYSTAL, "sources": {
        "data/items/items.xml": grants.CRYSTAL_XML_SHA,
        "data/items/appearances.dat": grants.CRYSTAL_APPEARANCE_SHA,
    }, "records": records}


def admit(root, document, order):
    packet = json.loads((root / CAPTURE).read_bytes())
    records = packet["records"]
    keys = {row["production_definition"]["production_key"] for row in records}
    if (packet["schema"] != SCHEMA or packet["source_revision"] != grants.CRYSTAL
            or keys != {f"{PREFIX}{item}" for item in IDS} or len(records) != len(IDS)
            or not all(is_map_field(row) for row in records)):
        raise ValueError("Campfire source capture disagreement")
    if keys & {row["production_definition"]["production_key"] for row in document["records"]}:
        raise ValueError("Campfire conflicts with an existing provider")
    document["records"].extend(records)
    document["records"].sort(key=order)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--crystal-xml", type=Path, required=True)
    parser.add_argument("--appearances", type=Path, required=True)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = ROOT / CAPTURE
    expected = encode_native_profile(capture(ROOT, args.crystal_xml, args.appearances))
    if args.check:
        if output.read_bytes() != expected:
            raise SystemExit("Campfire source capture is stale")
    else:
        output.write_bytes(expected)


if __name__ == "__main__":
    main()
