"""Profile the Items the Global client trades in Market that no other owner admits.

Owner decision 2026-12-25: the Global Cyclopedia capture is the newest source, so every Item it
marks tradeable needs a native profile. Identity comes from the canonical definition, custody and
collision from client appearances, and displayed values from the capture. A donor XML
row adds only its item type. The capture shows no combat value for a mayhem, remedy or carving
weapon or a golden replica, and a held weapon without one refuses every attack and spell, so such
a ware has no equipment slot. No use effect is inferred.
"""

import argparse
import copy
import hashlib
import json
import re
from collections import Counter
from pathlib import Path

import boss_corpse_profiles as crystal
import grizzly_shop_profiles as accepted
import market_combat_profiles
import qengine_reward_item_profiles as donor
from crystal_equipment_slice_4 import global_augments
from import_cyclopedia_global import (
    SLOTS,
    apply_stats,
    capture_weights,
    load_capture,
    project_item_authoring,
)
from native_item_consumer_facts import complete_marketability

source = donor.source
ROOT = Path(__file__).resolve().parents[2]
FRAGMENTS = (
    "content/items/definitions/spell-native-profiles.json",
    "content/items/definitions/starting-loadout-profiles.json",
    "content/items/definitions/srx1-item-updates.json",
)
CRYSTAL_BINDINGS = "imports/crystalserver/bindings/items.json"
EXTRA_BINDINGS = "tools/content-schema/native-gameplay/cloot3-item-bindings.json"
PACKET = "tools/content-schema/native-gameplay/market-ware-item-profiles.json"
BINDINGS = "tools/content-schema/native-gameplay/market-ware-item-bindings.json"
LATEST = "docs/reference/content-prep/client-items-20261225/appearances.json"
CYCLOPEDIA = "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
SCHEMA = "OTERYN_MARKET_WARE_ITEM_PROFILES/v1"
PREFIX = "oteryn:item.tibia.i"
K, U, NA = source.K, source.U, source.NA


def item_ref(identifier):
    return {
        "family": "Item",
        "key": f"{PREFIX}{identifier}",
        "revision": "definition-r1",
    }


def item_key(row):
    return row["production_definition"]["production_key"]


def definitions(root):
    return {
        row["definition"]["identity"]["key"]: row["definition"]
        for path in sorted((root / "content/items/definitions").glob("items-*.json"))
        for row in json.loads(path.read_bytes())["records"]
    }


def appearance_source(root):
    raw = (root / LATEST).read_bytes()
    document = json.loads(raw)
    return {
        "path": LATEST,
        "sha256": hashlib.sha256(raw).hexdigest(),
        "appearances_sha256": document["appearances_sha256"],
    }, document["items"]


def latest_objects(items, rows):
    engine = source.engine_items
    objects = {}
    for key, item in items.items():
        identifier = int(key)
        raw = bytes.fromhex(item["raw_hex"])
        appearance = engine.decode_appearance_object(raw)
        flags = appearance["flags"]
        basic = rows[identifier]["basic"]
        # The newer client moved vocation and level out of the Market submessage.
        requirements = engine.decode_submessage(
            dict(engine.protobuf_fields(raw))[3],
            {62: ("profession", "u*"), 63: ("level", "u")},
        )
        professions = [
            engine.PLAYER_PROFESSION_NAMES[v] + "s"
            for v in requirements.get("profession", [])
        ]
        slot = flags.get("clothes.slot")
        position = {
            0: "both hands",
            1: "head",
            3: "container",
            5: "shield hand",
            7: "legs",
            8: "feet",
            9: "finger",
        }.get(slot)
        if (
            appearance["id"] != identifier
            or appearance["name"] != item["name"]
            or flags.get("market.trade_as_object_id") != identifier
            or flags.get("market.show_as_object_id") != identifier
            or not rows[identifier]["tradeable_in_market"]
            or requirements.get("level")
            != (int(basic["Required Level"]) if "Required Level" in basic else None)
            or ", ".join(professions) != basic.get("Vocations", "")
            or bool(flags.get("flags.container")) != ("Capacity" in basic)
            or position != basic.get("Body Position")
        ):
            raise ValueError(f"MARKET_WARE_APPEARANCE_CONFLICT:{identifier}")
        flags.update(requirements)
        objects[identifier] = appearance
    return objects


def latest_facts(record, appearance, basic):
    flags = appearance["flags"]
    semantics = record["semantics"]
    if flags.get("flags.expirestop"):
        # No duration, active form or place-dependent effect is shown.
        semantics["temporal"] = U
    if "Body Position" in basic:
        semantics["equipment"] = slot_pattern(basic, SLOTS[basic["Body Position"]])
    if "Capacity" in basic:
        # Drop the generic container default before applying the displayed capacity.
        semantics["container"] = U
    apply_stats(record, basic, Counter())
    if "Augments" in basic:
        record["attributes"]["spell_augments"] = global_augments(basic["Augments"])
    if flags["market.category"] == 27 and flags.get("flags.dual_wielding"):
        semantics["weapon"]["value"]["weapon_type"] = K("FIST")
    if "Elemental Bond" in basic:
        bond = {
            "kind": "ELEMENTAL_BOND",
            "parameter": K(
                {"kind": "ELEMENT", "value": basic["Elemental Bond"].upper()}
            ),
            "evaluation_phase": U,
            "priority": U,
            "target_domain": U,
        }
        semantics["skill_modifiers"] = K({"modifiers": K([bond])})


def packet(root):
    path = root / PACKET
    if not path.exists():
        return {"records": []}
    document = json.loads(path.read_bytes())
    if document["schema"] != SCHEMA or document["client_sha256"] != donor.CLIENT_SHA:
        raise ValueError("MARKET_WARE_PACKET_SOURCE")
    provenance, items = appearance_source(root)
    additional = document["additional_client"]
    if additional["items"].keys() != items.keys() or any(
        additional[k] != v for k, v in provenance.items()
    ):
        raise ValueError("MARKET_WARE_APPEARANCE_SOURCE")
    return document


def unowned(root, wares):
    """Return the wares that have no profile from any other owner."""
    own = {item_key(row) for row in packet(root)["records"]}
    present = {
        item_key(row)
        for path in FRAGMENTS
        for row in json.loads((root / path).read_bytes())["records"]
    }
    return [i for i in wares if f"{PREFIX}{i}" not in present - own]


def complete_displayed(identifier, semantics, basic, *, armed=False):
    """Fill the facts the Global Item dialog shows, or shows to be unrestricted."""
    if (
        "Capacity" in basic
        and semantics["container"].get("value", {}).get("capacity") is None
    ):
        semantics["container"] = K({"capacity": K(int(basic["Capacity"]))})
    if "Total Charges" in basic:
        semantics["charges"] = K({"count": K(int(basic["Total Charges"]))})
    patterns = (
        semantics["equipment"].get("value", {}).get("patterns", {}).get("value", [])
    )
    if len(patterns) != 1:
        return
    if patterns[0]["primary_slot"] == K("WEAPON") and not armed:
        semantics["equipment"] = copy.deepcopy(U)
        return
    # The dialog names a required level or vocation whenever the Item has one.
    vocations = [
        name.strip().upper().removesuffix("S")
        for name in basic.get("Vocations", "").split(",")
        if name
    ]
    shown = {"level": int(basic.get("Required Level", "0")), "vocations": vocations}
    for field, value in shown.items():
        if patterns[0][field]["state"] == "UNKNOWN":
            patterns[0][field] = K(value)
        elif patterns[0][field] != K(value):
            raise ValueError(f"MARKET_WARE_EQUIP_CONFLICT:{identifier}:{field}")


def slot_pattern(basic, slot=None):
    slot = slot or {"extra slot": "EXTRA", "container": "CONTAINER"}.get(
        basic.get("Body Position")
    )
    if slot is None:
        return None
    return K(
        {
            "patterns": K(
                [
                    {
                        "pattern_id": 1,
                        "primary_slot": K(slot),
                        "additional_reserved_slots": K(
                            ["SHIELD"]
                            if basic.get("Body Position") == "both hands"
                            else []
                        ),
                        "mutually_exclusive_groups": K([]),
                        "vocations": copy.deepcopy(U),
                        "level": copy.deepcopy(U),
                        "compatibility_rule": copy.deepcopy(NA),
                    }
                ]
            )
        }
    )


def speed(semantics):
    modifiers = semantics["skill_modifiers"].get("value", {}).get("modifiers", {})
    return sum(
        row["parameter"]["value"]["value"]
        for row in modifiers.get("value", [])
        if row["kind"] == "SPEED"
    )


def binding_rows(root):
    accepted_rows = source.binding_index((root / CRYSTAL_BINDINGS).read_bytes())
    for row in json.loads((root / EXTRA_BINDINGS).read_bytes()):
        accepted_rows[row["external_id"]] = row
    return accepted_rows


def capture(root=ROOT):
    xml_raw = (root / donor.XML).read_bytes()
    client_raw = (root / donor.CLIENT).read_bytes()
    if (
        hashlib.sha256(xml_raw).hexdigest() != donor.XML_SHA
        or hashlib.sha256(client_raw).hexdigest() != donor.CLIENT_SHA
    ):
        raise ValueError("MARKET_WARE_SOURCE_PIN")
    xml = source.xml_index(xml_raw)
    objects = source.engine_items.load_appearance_objects(client_raw)
    canonical = definitions(root)
    rows = load_capture(root)
    weights = capture_weights(rows)
    provenance, items = appearance_source(root)
    latest = latest_objects(items, rows)
    if latest.keys() & objects.keys():
        raise ValueError("MARKET_WARE_CLIENT_OVERLAP")
    objects.update(latest)
    # A worn or lit form has no client market entry; its base Item is the traded ware.
    wares = unowned(
        root,
        sorted(
            i
            for i, r in rows.items()
            if r["tradeable_in_market"]
            and (i not in objects or objects[i]["flags"].get("flags.market"))
        ),
    )
    absent = [i for i in wares if i not in objects]
    undefined = [
        i
        for i in wares
        if i in objects and i not in latest and f"{PREFIX}{i}" not in canonical
    ]
    selected = [
        i
        for i in wares
        if i in objects and (i in latest or f"{PREFIX}{i}" in canonical)
    ]
    policies = {
        row["server_item_id"]: row
        for row in source.policies(
            client_raw, xml_raw, frozenset(selected) - latest.keys()
        )
    }
    for identifier, appearance in latest.items():
        flags = appearance["flags"]
        policies[identifier] = {
            "movable": not flags.get("flags.unmove", False),
            "pickupable": flags.get("flags.take", False),
            "block_solid": flags.get("flags.unpass", False),
            "block_projectile": flags.get("flags.unsight", False),
            "has_height": flags.get("flags.height", False),
        }
    bindings = binding_rows(root)
    extra = []
    records = []
    for identifier in selected:
        appearance = objects[identifier]
        flags = appearance["flags"]
        basic = rows[identifier]["basic"]
        if not flags.get("flags.take") or (
            "Total Expire Time" in basic
            and not (
                identifier in latest
                and flags.get("flags.expirestop")
                and basic["Total Expire Time"] == "unknown"
            )
        ):
            raise ValueError(f"MARKET_WARE_CLIENT_CUSTODY:{identifier}")
        record = source.profile(
            identifier, None, appearance, policies[identifier], bindings, None
        )
        semantics = record["semantics"]
        semantics["physical"]["value"]["weight"] = K(weights[identifier])
        semantics["presentation"]["value"]["description"] = K(
            basic.get("Description", "")
        )
        if identifier in latest:
            latest_facts(record, appearance, basic)
        else:
            definition = canonical[f"{PREFIX}{identifier}"]
            node = xml.get(identifier)
            kind = source.attrs(node).get("type") if node is not None else None
            if kind == "key":
                semantics["classification"]["value"]["item_type"] = K("KEY")
            if "Capacity" in basic or (
                definition["semantics"]["container"]["state"] == "KNOWN"
            ):
                semantics["classification"]["value"]["item_type"] = K("CONTAINER")
                semantics["container"] = copy.deepcopy(U)
            semantics["charges"] = copy.deepcopy(NA)
            # A charge or modifier shown by the capture is applied by its own owner.
            if "Skill Boost" in basic:
                semantics["skill_modifiers"] = copy.deepcopy(U)
            if flags.get("flags.liquidcontainer"):
                semantics["fluid"] = K({"fluid_type": copy.deepcopy(NA)})
            semantics["equipment"] = (
                slot_pattern(basic) or copy.deepcopy(U)
                if flags.get("flags.clothes")
                else copy.deepcopy(NA)
            )
            for group in ("physical", "stack"):
                if accepted.known_conflict(
                    definition["semantics"][group], semantics[group]
                ):
                    raise ValueError(
                        f"MARKET_WARE_CANONICAL_CONFLICT:{identifier}:{group}"
                    )
            semantics = accepted.accepted_first(definition["semantics"], semantics)
        complete_displayed(
            identifier,
            semantics,
            basic,
            armed=identifier in latest and "Attack" in basic,
        )
        record["semantics"] = {
            key: value for key, value in semantics.items() if value != U
        }
        crystal.complete_source_top_order(record, appearance)
        record["attributes"]["speed_bonus"] = speed(semantics)
        record["authoring"]["item"]["revision"] = "market-ware-global-15.30"
        reference = item_ref(identifier)
        binding = bindings.get(str(identifier))
        if binding is None:
            # Crystal src/items/items.cpp:163-171 indexes by appearance ID.
            # This binding identifies the server namespace, not an XML stat source.
            binding = {
                "source_key": "oteryn:source.crystalserver",
                "source_revision": crystal.PIN,
                "identity_namespace": "ots/item_server_id",
                "external_id": str(identifier),
                "target": reference,
                "disposition": "EXACT",
            }
            extra.append(binding)
        if binding["target"] != reference or binding["disposition"] != "EXACT":
            raise ValueError(f"MARKET_WARE_EXACT_BINDING:{identifier}")
        record["production_binding"] = binding
        record["production_definition"] = {
            "family": "Item",
            "production_key": reference["key"],
            "revision_ref": reference["revision"],
        }
        if identifier in latest:
            complete_marketability([record], {reference["key"]: True})
        records.append(record)
    if not latest.keys() <= set(selected):
        raise ValueError("MARKET_WARE_LATEST_OWNERSHIP")
    lines = {identifier: n for n, identifier in enumerate(rows, 1)}
    raw_lines = {
        int(match[1]): n
        for n, line in enumerate((root / LATEST).read_text().splitlines(), 1)
        if (match := re.match(r'\s*"(\d+)":', line))
    }
    provenance["cyclopedia"] = CYCLOPEDIA
    provenance["items"] = {
        str(i): {
            "appearance_line": raw_lines[i],
            "cyclopedia_line": lines[i],
            "flags": obj["flags"],
        }
        for i, obj in latest.items()
    }
    return {
        "schema": SCHEMA,
        "client_sha256": donor.CLIENT_SHA,
        "additional_client": provenance,
        # Global Items this client build does not ship, then the ones without a definition.
        "absent_from_client": absent,
        "without_definition": undefined,
        "records": records,
    }, extra


def extend_definitions(root, records, authoring, rows):
    """Append only the new client identities, preserving prior Item ordinals."""
    document = packet(root)
    items = document["additional_client"]["items"]
    existing = {row["identity"]["key"] for row in records}
    profiles = {item_key(row): row for row in document["records"]}
    additions = {}
    for identifier in sorted(map(int, items)):
        identity = item_ref(identifier)
        key = identity["key"]
        if key in existing:
            raise ValueError(f"MARKET_WARE_DUPLICATE_DEFINITION:{key}")
        profile = profiles[key]
        definition = {
            "identity": identity,
            "kind": "Item",
            "client_projection": "ClientSafe",
            "materializable": profile["admission"]["materializable"],
            "stack_class": profile["admission"]["stack_class"],
            "semantics": copy.deepcopy(profile["semantics"]),
        }
        additions[("Item", key, identity["revision"])] = definition
    records.extend(additions.values())
    authoring.update(project_item_authoring(root, additions, {}, rows=rows))


def complete_records(root, records, order):
    """Append the captured profiles; an Item another owner admits must leave the packet."""
    present = {item_key(row) for row in records}
    market = packet(root)["records"]
    market_combat_profiles.admit(root, market)
    for row in market:
        if item_key(row) in present:
            raise ValueError(f"MARKET_WARE_HAS_ANOTHER_OWNER:{item_key(row)}")
        records.append(copy.deepcopy(row))
    records.sort(key=order)


def encode(document):
    rows = ",\n".join(
        json.dumps(row, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        for row in document["records"]
    )
    head = json.dumps(
        {key: value for key, value in document.items() if key != "records"},
        ensure_ascii=False,
    )
    return (head[:-1] + ', "records": [\n' + rows + "\n]}\n").encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    check = parser.parse_args().check
    document, extra = capture()
    outputs = {
        PACKET: encode(document),
        BINDINGS: json.dumps(extra, indent=2).encode() + b"\n",
    }
    for path, raw in outputs.items():
        if not check:
            (ROOT / path).write_bytes(raw)
        elif (ROOT / path).read_bytes() != raw:
            raise SystemExit(f"market ware drift: {path}")
    print(
        f"{len(document['records'])} profiles, {len(extra)} bindings,",
        f"{len(document['absent_from_client'])} not in the client,",
        f"{len(document['without_definition'])} without a definition",
    )


if __name__ == "__main__":
    main()
