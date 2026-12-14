"""Generate the Down the Drain reset layers alongside the retained Crystal layers."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DIRECTORY = ROOT / "content/encounters/world-changes"
SOURCE = DIRECTORY / "down-the-drain-source.json"
LAYERS = DIRECTORY / "layers.json"
CATALOGUE = DIRECTORY / "owner-catalogue.json"


def variants(source):
    entry = tuple(source["entry"])
    landing = tuple(source["cave_return"])
    homes = list(map(tuple, source["homes"] + source["additional_homes"]))
    # Keep the approach and every spawn home walkable on both days so a reset
    # cannot strand an explorer. The entrance and crossing vary above ground.
    cave = {position: 231 for position in homes}
    cave[landing] = source["ground"]
    crossing = [
        (entry[0], y, entry[2])
        for y in range(source["surface_return"][1] + 1, entry[1])
    ]
    for key, active in (("drained", True), ("flooded", False)):
        tiles = {**cave, **dict.fromkeys(crossing, 231 if active else 4599)}
        tiles[entry] = source["ground"] if active else 4515
        yield {
            "key": f"down_the_drain/{key}",
            "source": str(SOURCE.relative_to(ROOT)),
            "tiles": [
                {"position": position, "flags": 0, "entries": [[ground, None, None]]}
                for position, ground in sorted(
                    tiles.items(), key=lambda row: row[0][::-1]
                )
            ],
        }


def render_layers(document):
    lines = [
        "{",
        '  "schema": ' + json.dumps(document["schema"]) + ",",
        '  "source_revision": ' + json.dumps(document["source_revision"]) + ",",
        '  "spawn_gates": '
        + json.dumps(document["spawn_gates"], separators=(",", ":"))
        + ",",
        '  "layers": [',
    ]
    for index, layer in enumerate(document["layers"]):
        lines.append(
            "    {"
            + ", ".join(
                json.dumps(key) + ": " + json.dumps(layer[key])
                for key in ("key", "source", "blob", "successor_appearances")
                if key in layer
            )
            + ', "tiles": ['
        )
        lines.extend(
            "      "
            + json.dumps(tile, separators=(",", ":"))
            + ("," if i + 1 < len(layer["tiles"]) else "")
            for i, tile in enumerate(layer["tiles"])
        )
        lines.append("    ]}" + ("," if index + 1 < len(document["layers"]) else ""))
    return "\n".join([*lines, "  ]", "}", ""])


def project(document):
    source = json.loads(SOURCE.read_text())
    document["layers"] = sorted(
        [
            *(
                layer
                for layer in document["layers"]
                if not layer["key"].startswith("down_the_drain/")
            ),
            *variants(source),
        ],
        key=lambda layer: layer["key"],
    )
    document["spawn_gates"] = [
        *(
            gate
            for gate in document.get("spawn_gates", [])
            if gate["layer"] != "down_the_drain/drained"
        ),
        {
            "layer": "down_the_drain/drained",
            "creature": "oteryn:creature." + source["creature"],
            "homes": source["homes"],
            "additional_homes": source["additional_homes"],
        },
    ]
    return document


def catalogue():
    # Preserve unrelated rows and the catalogue's existing formatting.
    text = CATALOGUE.read_text()
    start = text.index('    {\n      "key": "down_the_drain"')
    end = text.index("\n    {", start + 1)
    row = json.loads(text[start:end].rstrip(",\n"))
    row["status"] = "QUALIFIED"
    evidence = {
        "path": str(SOURCE.relative_to(ROOT)),
        "locator": "Crystal spawn witnesses and bounded route",
    }
    if evidence not in row["evidence"]:
        row["evidence"].append(evidence)
    row["reason"] = (
        "The committed 307 permille reset selects the river crossing and the cave spawn membership."
    )
    row.pop("missing_facts", None)
    row["binding"] = {
        "kind": "reset_variant",
        "active": "down_the_drain/drained",
        "inactive": "down_the_drain/flooded",
    }
    encoded = json.dumps(row, indent=2)
    CATALOGUE.write_text(
        text[:start]
        + "\n".join("    " + line for line in encoded.splitlines())
        + ",\n"
        + text[end + 1 :]
    )


def refresh(text):
    # The Spider Nest recipe appends its compact layers and encounter after the rendered body.
    from build_spider_nest import append_layers, recipe

    nest = recipe(ROOT)
    document = json.loads(text)
    document.pop("encounters", None)
    document["layers"] = [
        layer
        for layer in document["layers"]
        if layer["key"] not in (nest["open_layer"], nest["sealed_layer"])
    ]
    return append_layers(render_layers(project(document)).encode(), nest)


if __name__ == "__main__":
    LAYERS.write_bytes(refresh(LAYERS.read_text()))
    catalogue()
