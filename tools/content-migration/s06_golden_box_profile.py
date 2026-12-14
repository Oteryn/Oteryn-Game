"""Admit each Global Demonosaur Box using its matching official client object."""
import hashlib
import json
import xml.etree.ElementTree as ET

import qengine_reward_item_profiles as items

SHARD = "content/items/definitions/items-27500-27999.json"
PROOF = "tools/content-schema/native-gameplay/s06-golden-box-profile.json"
RED_PROOF = "tools/content-schema/native-gameplay/s06-red-box-profile.json"


def profile(definition, item, colour, citation_revision, client, xml, obj):
    source = items.source
    flags = obj["flags"]
    if (obj["name"].casefold() != f"demon in a {colour} box"
            or not flags.get("flags.cumulative")
            or not flags.get("flags.take")
            or any(flags.get("flags." + flag) for flag in ("unmove", "container", "unpass"))):
        raise ValueError(f"{colour} Demon Box client identity or portable flags drift")
    # The 15.30 appearance marks both items cumulative. Wiki supplies the 2 oz weight.
    semantics = definition["semantics"]
    if semantics["physical"]["value"]["weight"] != source.K(200) or not (
        semantics["stack"]["value"]["stackable"] == source.K(True)
    ):
        raise ValueError(f"{colour} Demon Box physical facts drift")
    node = ET.Element("item", id=str(item), name=obj["name"])
    ET.SubElement(node, "attribute", key="weight", value="200")
    physical, = source.policies(client, xml, {item})
    record = source.profile(item, node, obj, physical, {}, None)
    record["semantics"] = items.accepted.accepted_first(semantics, record["semantics"])
    record["production_definition"] = {
        "family": "Item", "production_key": definition["identity"]["key"], "revision_ref": "definition-r1",
    }
    record["production_binding"] = {
        "source_key": "oteryn:source.tibiawiki",
        "source_revision": citation_revision,
        "identity_namespace": "tibiawiki/item_id",
        "external_id": str(item),
        "disposition": "EXACT",
        "target": definition["identity"],
    }
    record["production_binding_qualification"] = None
    return record


def admit(root, generated, profile_path, manifest_path, order, canonical):
    client = (root / items.CLIENT).read_bytes()
    xml = (root / items.XML).read_bytes()
    if hashlib.sha256(client).hexdigest() != items.CLIENT_SHA:
        raise ValueError("Demon Box client appearance source drift")
    if hashlib.sha256(xml).hexdigest() != items.XML_SHA:
        raise ValueError("Demon Box client policy source drift")
    objects = items.source.engine_items.load_appearance_objects(client)
    definitions = json.loads((root / SHARD).read_bytes())["records"]
    records = []
    for item, colour, proof, citation, revision in (
        (50062, "red", RED_PROOF, "https://www.tibiawiki.com.br/?oldid=424604",
         "tibiawiki-br-page63837-r424604"),
        (50063, "golden", PROOF, "https://tibia.fandom.com/?curid=107913",
         "fandom-page107913-20260727"),
    ):
        key = f"oteryn:item.tibia.i{item}"
        definition = next(row["definition"] for row in definitions
                          if row["definition"]["identity"]["key"] == key)
        record = profile(definition, item, colour, revision, client, xml, objects[item])
        generated[proof] = (
            json.dumps({"url": citation, "appearance_sha256": items.CLIENT_SHA,
                        "records": [record]}, indent=2) + "\n"
        ).encode()
        records.append(record)
    items.admit_records(root, generated, profile_path, manifest_path, order, canonical, records)
