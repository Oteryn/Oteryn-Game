"""Capture the exact Crystal Cradle scene items."""
import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CAPTURE = "tools/content-schema/native-gameplay/cradle-item-profiles.json"
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
IDS = {2184, 42075}
DIGESTS = {
    "items.xml": "8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509",
    "appearances.dat": "17a72b30b5c3c9ca8c1283cfb2febd2a93a145ff8ab66916f7a412d0f1dee5a1",
}


def capture(directory):
    sys.path.insert(0, str(ROOT / "tools/content-schema/native-gameplay"))
    import build_source_item_profiles as source
    from grizzly_shop_profiles import accepted_first

    raw = {name: (directory / name).read_bytes() for name in DIGESTS}
    if {name: hashlib.sha256(data).hexdigest() for name, data in raw.items()} != DIGESTS:
        raise ValueError("Cradle Crystal source digest")
    xml = source.xml_index(raw["items.xml"])
    objects = source.engine_items.load_appearance_objects(raw["appearances.dat"])
    physics = {row["server_item_id"]: row for row in source.policies(
        raw["appearances.dat"], raw["items.xml"], IDS
    )}
    bindings = source.binding_index((ROOT / "imports/crystalserver/bindings/items.json").read_bytes())
    definitions = {}
    for path in (ROOT / "content/items/definitions").glob("items-*.json"):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            definitions[definition["identity"]["key"]] = definition
    records = []
    for item in sorted(IDS):
        binding = bindings[str(item)]
        key = f"oteryn:item.tibia.i{item}"
        definition = definitions[key]
        if binding["target"] != definition["identity"] or binding["disposition"] != "EXACT":
            raise ValueError(f"Cradle source binding for {item}")
        row = source.profile(item, xml.get(item), objects[item], physics[item], bindings, None)
        row["semantics"] = accepted_first(definition.get("semantics", {}), row["semantics"])
        row.update(
            production_binding=binding,
            production_definition={"family": "Item", "production_key": key, "revision_ref": "definition-r1"},
        )
        records.append(row)
    return {"revision": REVISION, "source_sha256": DIGESTS, "records": records}


def admit(root, generated, profile_path, manifest_path, order, encode):
    retained = json.loads((root / CAPTURE).read_bytes())
    rows = retained["records"]
    if (retained["revision"] != REVISION or retained["source_sha256"] != DIGESTS
            or [int(row["production_binding"]["external_id"]) for row in rows] != sorted(IDS)):
        raise ValueError("Cradle capture identity")
    document = json.loads(generated[profile_path])
    present = {row["production_definition"]["production_key"]: row for row in document["records"]}
    for row in rows:
        key = row["production_definition"]["production_key"]
        if key in present:
            existing = present[key]
            from srx1_profile_updates import same_projected_record

            if existing != row and not same_projected_record(existing, row) and (
                key != "oteryn:item.tibia.i42075"
                or any(existing[field] != row[field] for field in (
                    "production_binding", "production_definition", "admission"
                ))
                or existing["authoring"]["item"] != row["production_binding"]["target"]
            ):
                raise ValueError(f"Cradle profile conflicts with existing owner: {key}")
            # The authored goo already has the same exact source identity and
            # ground custody. Keep its qualified top-order projection.
            continue
        if key == "oteryn:item.tibia.i42075":
            # The goo belongs to its Ground scene owner, which admits it later.
            continue
        document["records"].append(row)
    document["records"].sort(key=order)
    raw = encode(document)
    generated[profile_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = encode(manifest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("crystal_data", type=Path)
    args = parser.parse_args()
    (ROOT / CAPTURE).write_text(json.dumps(capture(args.crystal_data), indent=2, sort_keys=True) + "\n")
