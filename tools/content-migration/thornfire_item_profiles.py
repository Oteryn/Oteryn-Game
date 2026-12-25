"""Admit the two bucket operands retained in the qualified Oteryn WVAR snapshot."""
import hashlib
import json
from pathlib import Path

PATH = "tools/content-schema/native-gameplay/thornfire-item-profiles.json"
KEYS = {"oteryn:item.tibia.i12722", "oteryn:item.tibia.i12819"}
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
SNAPSHOT = "cf5313d28590b2309848b7b0dd9907eeeb69a140c63eda718e517ca4a8e621fd"


def admit(root, generated, profile_path, manifest_path, order, canonical):
    from gathering_item_profiles import encode_native_profile

    overlay = json.loads((root / PATH).read_bytes())
    records = overlay["records"]
    if (overlay["source_revision"] != REVISION or len(records) != len(KEYS)
            or {row["production_definition"]["production_key"] for row in records} != KEYS):
        raise ValueError("invalid Thornfire bucket profile set")
    profile = json.loads(generated[profile_path])
    if any(row["production_definition"]["production_key"] in KEYS for row in profile["records"]):
        raise ValueError("duplicate Thornfire bucket profile")
    profile["records"] = sorted(profile["records"] + records, key=order)
    data = encode_native_profile(profile)
    generated[profile_path] = data
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(data).hexdigest()
    generated[manifest_path] = canonical(manifest)


def extract(source):
    if hashlib.sha256(source).hexdigest() != SNAPSHOT:
        raise ValueError("unexpected retained WVAR item snapshot")
    data = json.loads(source)
    return {
        "source_revision": data["source_revision"],
        "records": [row for row in data["records"] if row["production_definition"]["production_key"] in KEYS],
        "prepared_bucket_recipe": data["prepared_bucket_recipe"],
    }


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshot", type=Path, help="WVAR item profile snapshot at 982d52b00")
    rows = extract(parser.parse_args().snapshot.read_bytes())
    root = Path(__file__).resolve().parents[2]
    (root / PATH).write_text(json.dumps(rows, indent=2) + "\n")
