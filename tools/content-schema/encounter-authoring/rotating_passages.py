"""Project retained rotating passage recipes into compiler layer inputs."""
import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OWNER = ROOT / "content/encounters/world-changes"
SOURCE = OWNER / "rotating-passages.json"
LAYERS = OWNER / "layers.json"
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "world-authoring"))
from world_change_layers import merge_rows, render_layers


def tile(position, flags, entries):
    return {"position": position, "flags": flags, "entries": entries}


def project(document, root=ROOT):
    recipes = json.loads((root / SOURCE.relative_to(ROOT)).read_text())["passages"]
    prefixes = tuple(recipe["key"] + "/" for recipe in recipes)
    layers = []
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
            layers.append({"key": layer, "tiles": common + surfaces + [
                tile(other["return_to"], 0, [[recipe["ground"], None, None]])
                for other in recipe["gates"]
            ]})
    return merge_rows(document, "layers", layers, owns=lambda key: key.startswith(prefixes))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = render_layers(project(json.loads(LAYERS.read_bytes())))
    if args.check:
        if LAYERS.read_text() != output:
            raise SystemExit(f"{LAYERS} is stale")
    else:
        LAYERS.write_text(output)
