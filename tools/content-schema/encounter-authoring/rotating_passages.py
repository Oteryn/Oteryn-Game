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


def validate_recipes(recipes):
    def position(at):
        x, y, z = at
        return 0 <= x <= 65535 and 0 <= y <= 65535 and 0 <= z <= 15

    def positions(rows):
        return (1 <= len(rows) <= 256 and len({tuple(at) for at in rows}) == len(rows)
                and all(position(at) for at in rows))

    keys = [recipe["key"] for recipe in recipes]
    layers = [layer for recipe in recipes for layer in
              [recipe["closed_layer"], *(gate["layer"] for gate in recipe["gates"])]]
    if (not 1 <= len(recipes) <= 256 or not all(keys) or len(set(keys)) != len(keys)
            or not all(layers) or len(set(layers)) != len(layers)):
        raise ValueError("invalid rotating passage identities")
    for recipe in recipes:
        populations = recipe["populations"]
        if (not positions(recipe["homes"])
                or not positions([gate["entry"] for gate in recipe["gates"]])
                or not all(position(gate["return_to"]) for gate in recipe["gates"])
                or not position(recipe["arrival"]) or not position(recipe["exit"])
                or not 1 <= recipe["marker"] <= 65535
                or not 1000 <= recipe["respawn_ms"] <= 86400000
                or not 1 <= len(populations) <= 256 or len(set(populations)) != len(populations)
                or not all(key.startswith("oteryn:creature.") and 17 <= len(key.encode()) <= 512
                           for key in populations)):
            raise ValueError(f"invalid rotating passage placements for {recipe['key']}")


def project(document, root=ROOT):
    recipes = json.loads((root / SOURCE.relative_to(ROOT)).read_text())["passages"]
    validate_recipes(recipes)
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
