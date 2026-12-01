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


def project(document):
    recipes = json.loads(SOURCE.read_text())["passages"]
    validate_recipes(recipes)
    generated = {}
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
            generated[layer] = {"key": layer, "tiles": common + surfaces + [
                tile(other["return_to"], 0, [[recipe["ground"], None, None]])
                for other in recipe["gates"]
            ]}
    layers = []
    for layer in document["layers"]:
        key = layer["key"]
        if key in generated:
            layers.append(generated.pop(key))
        elif not any(key.startswith(recipe["key"] + "/") for recipe in recipes):
            layers.append(layer)
    layers.extend(generated[key] for key in sorted(generated))
    return {**document, "layers": layers}



def replace_layers(raw, layers):
    # Keep the other top-level values and the other generators' layer formatting byte for byte.
    decode = json.JSONDecoder().raw_decode

    def token(offset):
        return len(raw) - len(raw[offset:].lstrip())

    offset = token(raw.index("{") + 1)
    while True:
        key, offset = decode(raw, offset)
        start = token(raw.index(":", offset) + 1)
        _, end = decode(raw, start)
        if key == "layers":
            break
        offset = token(token(end) + 1)

    original = {}
    offset = token(start + 1)
    while offset < end - 1:
        layer, stop = decode(raw, offset)
        original[layer["key"]] = (layer, raw[offset:stop])
        offset = token(token(stop) + 1)

    rendered = []
    for layer in layers:
        prior, text = original.get(layer["key"], (None, None))
        rendered.append(text if layer == prior else json.dumps(layer, separators=(",", ":")))
    return raw[:start] + "[\n    " + ",\n    ".join(rendered) + "\n  ]" + raw[end:]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    raw = LAYERS.read_text()
    document = json.loads(raw)
    output = project(document)
    if output != document:
        if args.check:
            raise SystemExit(f"{LAYERS} is stale")
        LAYERS.write_text(replace_layers(raw, output["layers"]))
