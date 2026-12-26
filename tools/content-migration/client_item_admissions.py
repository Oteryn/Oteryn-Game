"""Admit Global Item references and the four missing bound source profiles."""

import copy
import hashlib
import json
from collections import Counter

import qengine_reward_item_profiles as donor
from boss_conditional_item_reference import definition
from import_cyclopedia_global import (
    UNKNOWN,
    apply_stats,
    capture_weights,
    group,
    known,
    load_capture,
)
from market_ware_item_profiles import complete_displayed, slot_pattern
from native_item_consumer_facts import client_objects
from srx1_profile_updates import same_projected_record

PACKET = "tools/content-schema/native-gameplay/client-item-admissions.json"


def packet(root):
    data = json.loads((root / PACKET).read_bytes())
    if data["schema"] != "OTERYN_CLIENT_ITEM_ADMISSIONS/v1":
        raise ValueError("Invalid client Item admission packet")
    return data


def displayed(semantics, entry, weight):
    basic = entry["basic"]
    semantics["physical"]["value"]["weight"] = known(weight)
    if "Description" in basic:
        semantics["presentation"]["value"]["description"] = known(basic["Description"])
    trade = group(
        semantics,
        "trade_restrictions",
        "account_binding_policy character_binding_policy tradeable vocations marketable",
    )
    trade["marketable"] = known(entry["tradeable_in_market"])
    if equipment := slot_pattern(basic):
        semantics["equipment"] = equipment
    complete_displayed(entry["id"], semantics, basic)


def extend_records(records, root, capture):
    """Keep references non-materializable until an exact native binding exists."""
    objects = client_objects(root)
    weights = capture_weights(capture)
    existing = {row["identity"]["key"]: row for row in records}
    for number in packet(root)["definitions"]:
        key = f"oteryn:item.tibia.i{number}"
        row = definition(key)
        appearance = objects[number]
        flags = appearance["flags"]
        sem = row["semantics"]
        sem["presentation"] = known(
            {"name": known(appearance["name"]), "description": UNKNOWN}
        )
        sem["physical"] = known(
            {
                "movable": known(not flags.get("flags.unmove", False)),
                "pickupable": known(flags.get("flags.take", False)),
            }
        )
        sem["stack"] = known(
            {
                "stackable": known(flags.get("flags.cumulative", False)),
                "stack_max": UNKNOWN,
            }
        )
        displayed(sem, capture[number], weights[number])
        apply_stats(row, capture[number]["basic"], Counter())
        if key not in existing:
            records.append(row)
            existing[key] = row
        elif existing[key] != row:
            raise ValueError(f"Conflicting client Item definition {key}")


def profiles(root):
    """Canary agrees with Crystal on the four XML policies. Global owns displayed facts."""
    source = donor.source
    ids = set(packet(root)["profiles"])
    xml = (root / donor.XML).read_bytes()
    bank = (root / donor.CLIENT).read_bytes()
    if (
        hashlib.sha256(xml).hexdigest() != donor.XML_SHA
        or hashlib.sha256(bank).hexdigest() != donor.CLIENT_SHA
    ):
        raise ValueError("Client Item source digest mismatch")
    nodes = source.xml_index(xml)
    objects = source.engine_items.load_appearance_objects(bank)
    bindings = source.binding_index(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )
    capture = load_capture(root)
    weights = capture_weights(capture)
    rows = []
    for facts in source.policies(bank, xml, ids):
        number = facts["server_item_id"]
        row = source.profile(
            number, nodes[number], objects[number], facts, bindings, None
        )
        if number in capture:
            displayed(row["semantics"], capture[number], weights[number])
        # The installed water pipe is scenery, like the ground carriers in quest_callback_profiles.
        if row["admission"]["legal_destinations"] == ["Ground"]:
            row["admission"]["materializable"] = False
        rows.append(row)
    return source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": rows}, bindings, ids
    )["records"]


def admit(provider, rows, order):
    existing = {
        r["production_definition"]["production_key"]: r for r in provider["records"]
    }
    for row in rows:
        key = row["production_definition"]["production_key"]
        if key in existing:
            if not same_projected_record(existing[key], row):
                raise ValueError(f"Conflicting client Item profile {key}")
        else:
            provider["records"].append(copy.deepcopy(row))
    provider["records"].sort(key=order)
