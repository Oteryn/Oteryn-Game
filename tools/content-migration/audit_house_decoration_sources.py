"""Check furniture transform target closure without inventing Item identities.

Source inputs are read-only donor snapshots. Output contains hashes and extracted
facts, never donor assets. This does not admit a rule or a replacement target.
"""

import argparse
import hashlib
import json
import re
import sys
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

from furniture_names import load_catalogue

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/content-schema/item-authoring"))
import engine_items
from appearance_membership import ADMITTED, IN_REPO_SOURCES

COVERAGE = "docs/reference/content-prep/season-20261107/house-decoration-rotation-coverage.json"
CATALOGUE = "tools/content-schema/native-gameplay/house-decoration-actions.json"
ROTATION_EXCEPTIONS = {
    (9034, 9039): "requires_dracoyle_decay_owner",
    (9039, 9035): "requires_dracoyle_decay_owner",
    (9040, 9034): "requires_dracoyle_decay_owner",
    (17358, 17356): "changes_container_capacity",
    (26096, 23398): "changes_static_walkability",
    (26098, 23396): "changes_static_walkability_and_container_capacity",
}
PINS = {
    "crystal": "201189f871d23597b82caf88fd611454a2ddefb8",
    "canary": "47dfd51f45280a59a1d3e50ba7edd573d7234446",
}
SOURCE_HASHES = {
    (
        "crystal",
        "data/items/items.xml",
    ): "8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509",
    (
        "crystal",
        "data/items/appearances.dat",
    ): "17a72b30b5c3c9ca8c1283cfb2febd2a93a145ff8ab66916f7a412d0f1dee5a1",
    (
        "canary",
        "data/items/items.xml",
    ): "1cf2992cdd7cc5b97bcf930b8c89676ec1627170008e995fd2576110e26022f2",
    (
        "canary",
        "data/items/appearances.dat",
    ): "aa44a154f30c7ed59acc25f246286396e4043851ef0b54ef3cf3951e46d1ce50",
}


def furniture_seed_ids():
    """Seed transforms from endpoints and targets. Only display names expand ranges."""
    catalogue = load_catalogue()
    return {
        item
        for table in ("wrap_transforms", "construction_kits")
        for row in catalogue[table]
        for item in row
    }


def donor_rotations(name, xml_raw, appearances):
    """Follow the furniture list and donor wrap entries through their form changes."""
    attributes = {}
    for node in ET.fromstring(xml_raw):
        low = int(node.get("id", node.get("fromid", "0")))
        high = int(node.get("id", node.get("toid", "0")))
        attrs = {a.get("key", "").lower(): a.get("value") for a in node}
        for item in range(low, high + 1):
            attributes[item] = attrs

    seeds = furniture_seed_ids()
    pending = seeds | {
        item
        for item, attrs in attributes.items()
        if "wrapableto" in attrs
        or attrs.get("primarytype", "").lower() in ("decoration", "furniture")
    }
    for item, record in appearances.items():
        if record["flags"].get("flags.wrap") or record["flags"].get("flags.unwrap"):
            pending.add(item)
    scanned, rotations = set(), []
    while pending:
        item = pending.pop()
        if item in scanned:
            continue
        scanned.add(item)
        attrs = attributes.get(item, {})
        if attrs.get("type", "").lower() in ("door", "magicfield", "teleport"):
            continue
        for operation in ("rotateto", "transformonuse", "decayto"):
            target = int(attrs.get(operation, "0"))
            if target <= 0:
                continue
            if target != item:
                pending.add(target)
            if operation == "rotateto":
                flags = appearances.get(item, {}).get("flags", {})
                rotations.append(
                    {
                        "donor": name,
                        "source": item,
                        "target": target,
                        "source_xml_type": attrs.get("type"),
                        "source_has_rotate_flag": bool(flags.get("flags.rotate")),
                        "target_in_donor_xml": target in attributes,
                        "target_in_donor_appearances": target in appearances,
                    }
                )
    return rotations


def current_appearances():
    spec = next(spec for spec in ADMITTED if spec["label"] == "client-15.30")
    raw = IN_REPO_SOURCES[spec["label"]].read_bytes()
    digest = hashlib.sha256(raw).hexdigest()
    if digest != spec["sha256"]:
        raise ValueError("HOUSE_DECORATION_CLIENT_APPEARANCES_DRIFT")
    return engine_items.load_appearance_objects(raw), digest


def rotation_coverage(donor_rows):
    """Compare independently extracted donor edges to the active House catalogue."""
    catalogue = json.loads((ROOT / CATALOGUE).read_bytes())
    rules = {}
    for row in catalogue["native_transforms"]:
        if row["kind"] != "ROTATE":
            continue
        item = row["item_id"]
        if item in rules:
            raise ValueError(f"duplicate admitted House rotation for {item}")
        rules[item] = row

    client, client_digest = current_appearances()
    result = []
    seen, matched = set(), set()
    for evidence in sorted(donor_rows, key=lambda row: (row["source"], row["donor"])):
        source, target = evidence["source"], evidence["target"]
        key = (evidence["donor"], source)
        if key in seen:
            raise ValueError(f"duplicate donor House rotation for {key}")
        seen.add(key)
        rule = rules.get(source)
        effective = rule["target"] if rule else None
        target_in_client = target in client
        if rule and not rule.get("noop") and effective == target:
            status = "admitted_pair"
            matched.add(source)
        elif (
            rule
            and rule.get("noop")
            and effective == source
            and rule["requested_target"] == target
            and not target_in_client
            and not evidence["target_in_donor_appearances"]
        ):
            status = "existing_noop_for_missing_target"
            matched.add(source)
        elif not rule and (source, target) in ROTATION_EXCEPTIONS:
            status = "documented_exception"
        elif target == source and not rule:
            status = "donor_self_target"
        elif evidence["source_has_rotate_flag"]:
            status = "different_pair" if rule else "missing_pair"
        else:
            status = "donor_rotate_flag_unset"
        client_flags = client.get(source, {}).get("flags", {})
        result.append(
            {
                **evidence,
                "target_in_client_15_30": target_in_client,
                "source_has_client_15_30_rotate_flag": bool(
                    client_flags.get("flags.rotate")
                ),
                "admitted_target": effective,
                "status": status,
            }
        )
        if status == "documented_exception":
            result[-1]["exception"] = ROTATION_EXCEPTIONS[source, target]

    return {
        "schema": "OTERYN_HOUSE_DECORATION_ROTATION_COVERAGE/v1",
        "sources": [
            {"donor": donor, "revision": PINS[donor], "path": path, "sha256": digest}
            for (donor, path), digest in sorted(SOURCE_HASHES.items())
        ],
        "client_appearances_sha256": client_digest,
        "admitted_catalogue": CATALOGUE,
        "counts": dict(Counter(row["status"] for row in result)),
        "donor_rotations": result,
        "unmatched_catalogue_sources": sorted(rules.keys() - matched),
    }


def unavailable_targets(xml_raw, appearance_ids, canonical_ids):
    """Crystal items.xml:65373-65378,70951-70955 contain the observed bad edges."""
    xml_ids = set()
    rows = []
    for node in ET.fromstring(xml_raw):
        low = int(node.get("id", node.get("fromid", "0")))
        high = int(node.get("id", node.get("toid", "0")))
        ids = range(low, high + 1)
        xml_ids.update(ids)
        attrs = {a.get("key", "").lower(): a.get("value") for a in node}
        if "wrapableto" not in attrs:
            continue
        for kind in ("rotateto", "transformonuse"):
            if kind in attrs:
                rows.extend((item, kind, int(attrs[kind])) for item in ids)
    return [
        {
            "source": item,
            "operation": kind,
            "target": target,
            "target_in_xml": target in xml_ids,
            "target_in_appearances": target in appearance_ids,
            "target_in_canonical_references": target in canonical_ids,
        }
        for item, kind, target in sorted(rows)
        if target not in appearance_ids or target not in canonical_ids
    ]


def capture(roots, *, coverage=False):
    bindings_path = "imports/crystalserver/bindings/items.json"
    reference_path = "content/world/definitions/reference.json"
    raw_bindings = (ROOT / bindings_path).read_bytes()
    raw_reference = (ROOT / reference_path).read_bytes()
    number = lambda key: int(key.removeprefix("oteryn:item.tibia.i"))
    bindings = {
        number(row["target"]["key"])
        for row in json.loads(raw_bindings)["bindings"]
        if row["disposition"] == "EXACT"
        and row["target"]["key"].startswith("oteryn:item.tibia.i")
    }
    references = {
        number(row["identity"]["key"])
        for row in json.loads(raw_reference)["records"]
        if row["identity"]["key"].startswith("oteryn:item.tibia.i")
    }
    sources, unavailable, rotations = [], [], []
    for name, root in roots.items():
        xml_path, appearance_path = "data/items/items.xml", "data/items/appearances.dat"
        xml_raw, appearance_raw = (
            (root / xml_path).read_bytes(),
            (root / appearance_path).read_bytes(),
        )
        for path, raw in ((xml_path, xml_raw), (appearance_path, appearance_raw)):
            digest = hashlib.sha256(raw).hexdigest()
            if digest != SOURCE_HASHES[(name, path)]:
                raise ValueError(
                    "HOUSE_DECORATION_DONOR_SOURCE_DRIFT:" + name + "/" + path
                )
            sources.append(
                {"donor": name, "revision": PINS[name], "path": path, "sha256": digest}
            )
        appearances = engine_items.load_appearance_objects(appearance_raw)
        if coverage:
            rotations.extend(donor_rotations(name, xml_raw, appearances))
            continue
        lines = xml_raw.decode().splitlines()
        for row in unavailable_targets(
            xml_raw, set(appearances), bindings & references
        ):
            target_line = next(
                i
                for i, line in enumerate(lines, 1)
                if re.search(
                    r'key="'
                    + row["operation"]
                    + r'" value="'
                    + str(row["target"])
                    + '"',
                    line,
                    re.IGNORECASE,
                )
            )
            unavailable.append(
                {"donor": name, "donor_locator": f"{xml_path}:{target_line}", **row}
            )
    if coverage:
        return rotation_coverage(rotations)
    return {
        "schema": "OTERYN_HOUSE_DECORATION_SOURCE_CLOSURE/v1",
        "sources": sources,
        "canonical_inputs": [
            {"path": path, "sha256": hashlib.sha256(raw).hexdigest()}
            for path, raw in (
                (bindings_path, raw_bindings),
                (reference_path, raw_reference),
            )
        ],
        "unavailable_transforms": unavailable,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--crystal", type=Path, required=True)
    parser.add_argument("--canary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--coverage", action="store_true")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    result = capture(
        {"crystal": args.crystal, "canary": args.canary}, coverage=args.coverage
    )
    from compact_record_json import encode

    payload = encode(result)
    if args.check:
        if args.output.read_bytes() != payload:
            raise SystemExit(f"House decoration audit drift: {args.output}")
    else:
        args.output.write_bytes(payload)
