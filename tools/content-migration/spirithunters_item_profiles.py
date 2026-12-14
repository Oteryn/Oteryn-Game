"""Qualify the two carried quest devices and the Nightstalker corpse chain."""
import hashlib
import json

import qengine_reward_item_profiles as items

DEVICES = {4049, 4050}
NIGHTSTALKER = {9001: (10, 9002), 9002: (300, 9003), 9003: (300, 9004), 9004: (60, 0)}


def admit(root, generated, profile_path, manifest_path, order, canonical):
    xml_raw = (root / items.XML).read_bytes()
    client_raw = (root / items.CLIENT).read_bytes()
    if (hashlib.sha256(xml_raw).hexdigest() != items.XML_SHA
            or hashlib.sha256(client_raw).hexdigest() != items.CLIENT_SHA):
        raise ValueError("Spirithunters Item source pin")
    source = items.source
    xml = source.xml_index(xml_raw)
    appearances = source.engine_items.load_appearance_objects(client_raw)
    bindings = source.binding_index((root / "imports/crystalserver/bindings/items.json").read_bytes())
    ids = DEVICES | NIGHTSTALKER.keys()
    physical = {row["server_item_id"]: row for row in source.policies(client_raw, xml_raw, ids)}
    records = []
    for item in sorted(ids):
        node = xml[item]
        attrs = source.attrs(node)
        record = source.profile(item, node, appearances[item], physical[item], bindings, None)
        if item in NIGHTSTALKER:
            if (int(attrs["duration"]), int(attrs["decayto"])) != NIGHTSTALKER[item]:
                raise ValueError(f"Nightstalker Item decay differs from Crystal: {item}")
            destinations = ["Ground"]
        else:
            destinations = ["CharacterInventory", "Ground"]
        if (record["admission"]["legal_destinations"] != destinations
                or record["admission"]["stack_class"] != "NonStackable"):
            raise ValueError(f"Spirithunters Item custody differs: {item}")
        records.append(record)
    records = source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": records}, bindings, ids
    )["records"]
    items.admit_records(root, generated, profile_path, manifest_path, order, canonical, records)
