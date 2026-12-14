#!/usr/bin/env python3
"""Extract Shadowthorn memberships from the retained, qualified Oteryn WVAR snapshot.
Pass the result of git show 982d52b008952b496995aa6e80d80a5e199436cc:content/encounters/world-changes/variants.json.
This imports the event membership only. The existing Oteryn terrain owns the tile geometry.
"""

import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PATH = ROOT / "content/encounters/world-changes"
SNAPSHOT = "0a23e99d5ca7d8cd146a888ede70d211089740b8d6f8cba48bcec2f525515978"


def generate(source: bytes) -> dict:
    if hashlib.sha256(source).hexdigest() != SNAPSHOT:
        raise ValueError("unexpected Oteryn WVAR variant snapshot")
    variant = next(row for row in json.loads(source) if row["key"] == "thornfire")
    roster = {
        row["key"]: [
            [spawn["position"], spawn["creature"], spawn["respawn_ms"]]
            for spawn in row["spawns"]
        ]
        for row in variant["variants"]
    }
    return {
        "extinguishing_goal": 500,
        "normal": roster["restored"],
        "burning": roster["burning"],
        "stations": sorted(
            [station["position"], station["appearance"]]
            for station in variant["stations"]
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("snapshot", type=Path)
    source = generate(parser.parse_args().snapshot.read_bytes())
    rows = ["{"]
    for name, value in source.items():
        if isinstance(value, list):
            rows.append(f'  "{name}": [')
            rows.extend("    " + json.dumps(row) + "," for row in value)
            rows[-1] = rows[-1].rstrip(",")
            rows.append("  ],")
        else:
            rows.append(f'  "{name}": {value},')
    rows[-1] = rows[-1].rstrip(",")
    (PATH / "thornfire-membership.json").write_text("\n".join([*rows, "}", ""]))

    catalogue = PATH / "owner-catalogue.json"
    text = catalogue.read_text()
    data = json.loads(text)
    index = next(
        i for i, entry in enumerate(data["entries"]) if entry["key"] == "thornfire"
    )
    entry = data["entries"][index]
    start = text.index('    {\n      "key": "thornfire",')
    end = text.index("\n    },", start) + len("\n    }")
    entry["status"] = "QUALIFIED"
    entry["reason"] = (
        "The shared counter owns restored and burning rosters, epoch-scoped fire credit, "
        "and save-time restoration. The 500-use World goal is native authoring based on "
        "the documented personal achievement count. The three Overseers represent prison release."
    )
    entry.pop("missing_facts", None)
    entry["binding"] = {"native_callbacks": "crates/gameplay/world-change/src/phase.rs"}
    catalogue.write_text(
        text[:start]
        + "\n".join("    " + line for line in json.dumps(entry, indent=2).splitlines())
        + text[end:]
    )


if __name__ == "__main__":
    main()
