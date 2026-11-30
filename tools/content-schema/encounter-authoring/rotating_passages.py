"""Project retained rotating passage recipes into compiler layer inputs."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OWNER = ROOT / "content/encounters/world-changes"
SOURCE = OWNER / "rotating-passages.json"
LAYERS = OWNER / "layers.json"


def tile(position, flags, entries):
    return {"position": position, "flags": flags, "entries": entries}


def project():
    recipes = json.loads(SOURCE.read_text())["passages"]
    document = json.loads(LAYERS.read_text())
    prior = [layer for layer in document["layers"]
             if not any(layer["key"].startswith(r["key"] + "/") for r in recipes)]
    for recipe in recipes:
        common = [
            tile(room["position"], room["flags"], room["entries"] +
                 ([[recipe["marker"], None, None]] if room["position"] == recipe["exit"] else []))
            for room in recipe["room_tiles"]
        ]
        for gate in [None, *recipe["gates"]]:
            surfaces = [
                tile(other["entry"], other["flags"],
                     other["entries"] + ([[recipe["marker"], None, None]] if gate == other else []))
                for other in recipe["gates"]
            ]
            layer = gate["layer"] if gate else recipe["closed_layer"]
            prior.append({"key": layer, "tiles": common + surfaces + [
                tile(other["return_to"], 0, [[recipe["ground"], None, None]])
                for other in recipe["gates"]
            ]})
    document["layers"] = sorted(prior, key=lambda layer: layer["key"])
    lines = ["{", f'  "schema": {json.dumps(document["schema"])},',
             f'  "source_revision": {json.dumps(document["source_revision"])},', '  "layers": [']
    for index, layer in enumerate(document["layers"]):
        header = ", ".join(f"{json.dumps(key)}: {json.dumps(value)}"
                           for key, value in layer.items() if key != "tiles")
        lines.append('    {' + header + ', "tiles": [')
        lines.extend("      " + json.dumps(tile, separators=(",", ":")) +
                     ("," if index + 1 < len(layer["tiles"]) else "")
                     for index, tile in enumerate(layer["tiles"]))
        lines.append("    ]}" + ("," if index + 1 < len(document["layers"]) else ""))
    return "\n".join([*lines, "  ]", "}", ""])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = project()
    if args.check:
        if LAYERS.read_text() != output:
            raise SystemExit(f"{LAYERS} is stale")
    else:
        LAYERS.write_text(output)
