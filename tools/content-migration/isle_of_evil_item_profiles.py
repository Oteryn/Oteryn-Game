"""Source-qualified native custody for the Isle of Evil mission items."""

import argparse
import hashlib
import json
import xml.etree.ElementTree as ET
from pathlib import Path

import grizzly_shop_profiles as shared
import qengine_reward_item_profiles as merger

PATH = "tools/content-schema/native-gameplay/isle-of-evil-item-profiles.json"
CORPSES = {
    "doctor_perhaps": 9402,
    "dirtbeard": 9403,
    "evil_mastermind": 9404,
    "monstor": 9405,
    "mephiles": 9406,
    "boogey": 9407,
}
IDS = {9201, 9234, 9308, 9389, 9390, *CORPSES.values()}
XML_SHA = shared.SOURCE_HASHES["items.xml"]


def qualify(root, witnesses):
    if set(witnesses) != {str(item) for item in IDS}:
        raise ValueError("Isle of Evil witness set")
    source = shared.source
    client = (root / merger.CLIENT).read_bytes()
    if hashlib.sha256(client).hexdigest() != merger.CLIENT_SHA:
        raise ValueError("Isle of Evil appearance source pin")
    xml = (
        "<items>" + "".join(witnesses[str(item)] for item in sorted(IDS)) + "</items>"
    ).encode()
    nodes = source.xml_index(xml)
    appearances = source.engine_items.load_appearance_objects(client)
    physical = {row["server_item_id"]: row for row in source.policies(client, xml, IDS)}
    bindings = source.binding_index(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )
    keys = {f"oteryn:item.tibia.i{item}" for item in IDS}
    definitions = {
        row["definition"]["identity"]["key"]: row["definition"]
        for shard in (root / "content/items/definitions").glob("items-*.json")
        for row in json.loads(shard.read_bytes())["records"]
        if row["definition"]["identity"]["key"] in keys
    }
    rows = []
    for item in sorted(IDS):
        key = f"oteryn:item.tibia.i{item}"
        definition = definitions[key]
        if (
            bindings[str(item)]["target"] != definition["identity"]
            or bindings[str(item)]["disposition"] != "EXACT"
        ):
            raise ValueError(f"Isle of Evil canonical identity {item}")
        row = source.profile(
            item, nodes[item], appearances[item], physical[item], bindings, None
        )
        is_corpse = item in CORPSES.values()
        destinations = ["Ground"] if is_corpse else ["CharacterInventory", "Ground"]
        if is_corpse:
            attributes = source.attrs(nodes[item])
            if attributes != {"duration": "500", "decayto": "0"}:
                raise ValueError(f"Isle of Evil corpse lifetime {item}")
        if row["admission"] != {
            "materializable": True,
            "stack_class": "NonStackable",
            "legal_destinations": destinations,
        }:
            raise ValueError(f"Isle of Evil item custody {item}")
        # The published nautical map weight rounds the donor's 8.19 oz to 8.20.
        if item == 9308:
            weight = row["semantics"]["physical"]["value"]["weight"]
            accepted = definition["semantics"]["physical"]["value"]["weight"]
            if (weight, accepted) != (source.K(819), source.K(820)):
                raise ValueError("Isle of Evil nautical map weight")
            row["semantics"]["physical"]["value"]["weight"] = accepted
        if "semantics" in definition:
            for field in ("physical", "stack", "container"):
                if shared.known_conflict(
                    definition["semantics"][field], row["semantics"][field]
                ):
                    raise ValueError(f"Isle of Evil canonical {field} conflict {item}")
            row["semantics"] = shared.accepted_first(
                definition["semantics"], row["semantics"]
            )
        rows.append(row)
    return source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": rows},
        bindings,
        IDS,
    )["records"]


def admit(root, generated, profile_path, manifest_path, order, canonical):
    packet = json.loads((root / PATH).read_bytes())
    if packet["source"] != XML_SHA:
        raise ValueError("Isle of Evil XML source pin")
    merger.admit_records(
        root,
        generated,
        profile_path,
        manifest_path,
        order,
        canonical,
        qualify(root, packet["witnesses"]),
    )


def bind_creatures(generated, creature_path, manifest_path, canonical):
    document = json.loads(generated[creature_path])
    found = set()
    for record in document["records"]:
        profile = record["profile"]
        name = profile["target"]["key"].removeprefix("oteryn:creature.")
        if name in CORPSES:
            found.add(name)
            details = profile["data"]["profile"]["details"]
            details["corpse_item"] = {
                "family": "Item",
                "key": f"oteryn:item.tibia.i{CORPSES[name]}",
                "revision": "definition-r1",
            }
            if not details["system_eligibility"]["reward_boss"]:
                raise ValueError(f"Isle of Evil rewardBoss flag drift: {name}")
            # The attack closure repeats the Creature profile; the native loader
            # requires both copies to be identical.
            closure = record.get("attack_definitions")
            if closure is not None:
                closure["profiles"] = [
                    profile if row["target"] == profile["target"] else row
                    for row in closure["profiles"]
                ]
    if found != CORPSES.keys():
        raise ValueError("Isle of Evil native creature set")
    raw = canonical(document)
    generated[creature_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest["creature_profiles"]["sha256"] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)


if __name__ == "__main__":
    import register_spell_families as registry
    import srx1_profile_updates
    from starting_loadout_profiles import FRAGMENT

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_xml", type=Path)
    args = parser.parse_args()
    raw = args.source_xml.read_bytes()
    if hashlib.sha256(raw).hexdigest() != XML_SHA:
        raise SystemExit("Isle of Evil XML source pin")
    nodes = shared.source.xml_index(raw)
    witnesses = {
        str(item): ET.tostring(nodes[item], encoding="unicode").strip()
        for item in sorted(IDS)
    }
    root = shared.ROOT
    (root / PATH).write_bytes(
        shared.encode({"source": XML_SHA, "witnesses": witnesses})
    )
    creature_path = registry.spell_import.PROVIDER_DESTINATIONS["creature_profiles"]
    inputs = (
        merger.PROFILE,
        registry.NATIVE_MANIFEST,
        creature_path,
        FRAGMENT,
        merger.PROOF,
    )
    files = {path: (root / path).read_bytes() for path in inputs}
    admit(
        root,
        files,
        merger.PROFILE,
        registry.NATIVE_MANIFEST,
        registry.provider_order,
        registry.spell_import.canonical_bytes,
    )
    bind_creatures(
        files,
        creature_path,
        registry.NATIVE_MANIFEST,
        registry.spell_import.canonical_bytes,
    )
    srx1_profile_updates.generate(
        root,
        files,
        merger.PROFILE,
        registry.NATIVE_MANIFEST,
        registry.provider_order,
        registry.spell_import.canonical_bytes,
    )
    registry.refresh_registered_loot(root, files)
    files.pop(merger.PROOF)
    files.pop(FRAGMENT)
    for path, content in files.items():
        (root / path).write_bytes(content)
