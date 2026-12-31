"""Project the retained Spider Nest recipe into the existing World change content."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DIRECTORY = ROOT / "content/encounters/world-changes"
RECIPE_PATH = "tools/content-schema/world-authoring/spider-nest.json"


def recipe(root):
    return json.loads((root / RECIPE_PATH).read_bytes())


def project_layers(source):
    def tile(position, *appearances):
        return {
            "position": position,
            "flags": None,
            "entries": [[appearance, None, None] for appearance in appearances],
        }

    entry, arrival = source["entry"]
    exit_cell, return_cell = source["exit"]
    # The pads keep the ground of the source map. A trapdoor such as 432 would drop the
    # player a floor before the passage checks the entry.
    pads = [
        tile(arrival, 355),
        tile(exit_cell, 355),
        tile(return_cell, 4517),
        tile(source["home"], 355),
    ]
    return [
        {"key": source["open_layer"], "tiles": [tile(entry, 4524), *pads]},
        # Web 12747 is decorative. A tile without walkable ground closes this entrance.
        {"key": source["sealed_layer"], "tiles": [tile(entry, 12747), *pads]},
    ]


def donor_bytes(raw, source):
    # Preserve and fingerprint the donor generator's bytes independently.
    marker = f',\n    {{"key":"{source["open_layer"]}"'
    original, separator, _ = raw.decode().partition(marker)
    return (original + "\n  ]\n}\n").encode() if separator else raw


def append_layers(raw, source):
    original = donor_bytes(raw, source).decode()
    append = ",\n" + ",\n".join(
        "    " + json.dumps(layer, separators=(",", ":"))
        for layer in project_layers(source)
    )
    return (
        original.removesuffix("\n  ]\n}\n")
        + append
        + '\n  ],\n  "encounters": '
        + json.dumps([source], indent=2)
        + "\n}\n"
    ).encode()


def main():
    source = recipe(ROOT)
    path = DIRECTORY / "layers.json"
    path.write_bytes(append_layers(path.read_bytes(), source))

    path = DIRECTORY / "owner-catalogue.json"
    catalogue = json.loads(path.read_bytes())
    row = next(entry for entry in catalogue["entries"] if entry["key"] == source["key"])
    row.update(
        status="QUALIFIED",
        reason="The saved nest selection owns entry, repeatable Mamma spawns and credited kills.",
        binding={
            "kind": "daily_encounter",
            "recipe": "content/encounters/world-changes/layers.json",
        },
    )
    row.pop("missing_facts", None)
    path.write_text(json.dumps(catalogue, ensure_ascii=False, indent=2) + "\n")


if __name__ == "__main__":
    main()
