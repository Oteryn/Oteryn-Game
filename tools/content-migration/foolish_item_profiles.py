"""Capture and admit the missing portable items used by Bozo's programme."""
import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DIRECTORY = "tools/content-schema/native-gameplay"
PACKET = DIRECTORY + "/foolish-item-profiles.json"
# Items that already have a native profile keep it; only the missing ones are admitted.
IDS = {118, 119, 130}
XML = "8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509"
APPEARANCES = "aa44a154f30c7ed59acc25f246286396e4043851ef0b54ef3cf3951e46d1ce50"


def capture(xml_path, appearances_path):
    sys.path.insert(0, str(ROOT / DIRECTORY))
    import build_source_item_profiles as source
    from import_cyclopedia_global import apply_profile_weights

    xml = xml_path.read_bytes()
    appearances = appearances_path.read_bytes()
    if hashlib.sha256(xml).hexdigest() != XML or hashlib.sha256(appearances).hexdigest() != APPEARANCES:
        raise ValueError("What a Foolish Quest item source digest")
    nodes = source.xml_index(xml)
    objects = source.engine_items.load_appearance_objects(appearances)
    facts = {row["server_item_id"]: row for row in source.policies(appearances, xml, IDS)}
    bindings = source.binding_index(source.BINDINGS.read_bytes())
    records = [
        source.profile(number, nodes[number], objects[number], facts[number], bindings, None)
        for number in sorted(IDS)
    ]
    bound = source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": records}, bindings, IDS
    )
    apply_profile_weights(bound["records"], ROOT)
    packet = {"schema": "OTERYN_FOOLISH_ITEM_PROFILES/v1", "crystal_xml_sha256": XML,
                  "canary_appearances_sha256": APPEARANCES, "records": bound["records"]}
    (ROOT / PACKET).write_text(json.dumps(packet, indent=2, sort_keys=True) + "\n")


def published(row):
    """The row as the provider publishes it: unknown semantics, top order and nulls elided."""
    row = {name: value for name, value in row.items() if value is not None}
    row["semantics"] = {
        name: value
        for name, value in row["semantics"].items()
        if value != {"state": "UNKNOWN"}
    }
    row["attributes"] = {
        name: value
        for name, value in row["attributes"].items()
        if value is not None and name not in ("always_on_top", "always_on_top_order")
    }
    return row


def admit(root, items, order):
    packet = json.loads((root / PACKET).read_bytes())
    records = packet["records"]
    keys = {f"oteryn:item.tibia.i{i}" for i in IDS}
    if (packet["schema"] != "OTERYN_FOOLISH_ITEM_PROFILES/v1"
            or packet["crystal_xml_sha256"] != XML
            or packet["canary_appearances_sha256"] != APPEARANCES
            or len(records) != len(keys)
            or {row["production_definition"]["production_key"] for row in records} != keys):
        raise ValueError("What a Foolish Quest item admission packet")
    existing = {row["production_definition"]["production_key"]: row for row in items["records"]}
    for row in records:
        key = row["production_definition"]["production_key"]
        if key in existing:
            # A regenerated provider already carries this admission in its
            # published form, with the Market fact that the consumer facts add;
            # any other difference is a foreign profile.
            admitted, present = published(row), published(existing[key])
            if "trade_restrictions" not in admitted["semantics"]:
                trade = present["semantics"].pop("trade_restrictions", {})
                if any(
                    name != "marketable" and value != {"state": "UNKNOWN"}
                    for name, value in trade.get("value", {}).items()
                ):
                    raise ValueError("Conflicting existing item profile " + key)
            if admitted != present:
                raise ValueError("Conflicting existing item profile " + key)
            continue
        existing[key] = row
    items["records"] = sorted(existing.values(), key=order)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crystal_xml", type=Path)
    parser.add_argument("canary_appearances", type=Path)
    args = parser.parse_args()
    capture(args.crystal_xml, args.canary_appearances)
