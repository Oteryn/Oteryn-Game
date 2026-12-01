"""Qualify the Wild Knowledge vortex's temporary outfit from pinned source facts."""
import argparse
import hashlib
import json
from pathlib import Path
import re

from build_source_world import fields

ROOT = Path(__file__).resolve().parents[3]
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
MOVEMENT = "data-global/scripts/quests/the_secret_library_quest/library_area/movements_mazzinor.lua"
HEADER = "src/creatures/creatures_definitions.hpp"
DONOR = {
    MOVEMENT: "d90a653a0f351aee84041df8a6087f68658bfa4bcdb5a8bf647bdc14bd3027f4",
    HEADER: "8fbc70bf2416b6e76f17cce3dc1b075f8a5451f0f85b522b0a4ae34cf2cccf94",
    "data/items/appearances.dat":
        "17a72b30b5c3c9ca8c1283cfb2febd2a93a145ff8ab66916f7a412d0f1dee5a1",
}
LOOK = 1065
KEY = "oteryn:outfit.source.crystal.mazzinor.look1065"
DEFAULTS = ["lookAddons", "lookBody", "lookFeet", "lookHead", "lookLegs", "lookMount", "lookTypeEx"]


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()


def build(root):
    blobs = {path: (root / path).read_bytes() for path in DONOR}
    for path, data in blobs.items():
        if hashlib.sha256(data).hexdigest() != DONOR[path]:
            raise ValueError(f"unexpected donor input {path}")
    if not re.search(rb"addOutfitCondition\(outfit,\s*\{\s*lookType\s*=\s*1065\s*\}\)", blobs[MOVEMENT]):
        raise ValueError("missing vortex outfit")
    defaults = blobs[HEADER].decode().split("struct Outfit_t {", 1)[1].split("};", 1)[0]
    if not all(re.search(rf"\b{field}\s*=\s*0\s*;", defaults) for field in DEFAULTS):
        raise ValueError("unexpected Outfit_t defaults")
    if LOOK not in {fields(member).get(1, [None])[0]
                    for member in fields(blobs["data/items/appearances.dat"])[2]}:
        raise ValueError("vortex outfit is absent from the pinned appearance catalogue")

    def source(path):
        data = blobs[path]
        blob = hashlib.sha1(f"blob {len(data)}\0".encode() + data).hexdigest()
        return dict(revision=REVISION, path=path, git_blob=blob, sha256=DONOR[path])

    record = dict(outfit_key=KEY, outfit_revision="source-outfit-r1", look_type=LOOK,
                  colours=[0, 0, 0, 0], addons=0, mount_key=None, creature=None,
                  source={**source(MOVEMENT), "explicit_fields": {"lookType": LOOK},
                          "defaulted_fields": DEFAULTS, "default_source": source(HEADER)})
    record["qualification_sha256"] = hashlib.sha256(canonical(record)).hexdigest()
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_root", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    record = build(args.source_root)
    bindings = ROOT / "content/presentations/bindings/spell-appearances.json"
    manifest_path = ROOT / "content/spells.manifest.json"
    document = json.loads(bindings.read_bytes())
    document["records"] = [row for row in document["records"] if row["outfit_key"] != KEY] + [record]
    raw = (json.dumps(document, ensure_ascii=False, indent=2) + "\n").encode()
    manifest = json.loads(manifest_path.read_bytes())
    manifest["spell_appearances"]["sha256"] = hashlib.sha256(raw).hexdigest()
    for path, payload in [(bindings, raw), (manifest_path, canonical(manifest) + b"\n")]:
        if args.check:
            if path.read_bytes() != payload:
                raise ValueError(f"stale vortex appearance {path}")
        else:
            path.write_bytes(payload)
    print(record["qualification_sha256"])


if __name__ == "__main__":
    main()
