"""Bind the authored Kilmaresh props to their recipe and the placement index."""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PROPS = "content/world/placements/authored-kilmaresh.json"
INDEX = "content/world/placements/index.json"


def main():
    document = json.loads((ROOT / PROPS).read_bytes())
    quest = document["quest"]
    raw = (ROOT / quest["path"]).read_bytes()
    definition, = (
        row["definition"] for row in json.loads(raw)["records"]
        if row["definition"]["identity"]["key"] == quest["key"]
    )
    recipe = definition["oteryn_recipe"]["payload"]["recipe"]
    roles = {target for stage in recipe["stages"] for target in stage["targets"]}
    if any(prop["role"] not in roles for prop in document["props"]):
        raise ValueError("Kilmaresh prop has no matching quest target")
    quest["sha256"] = hashlib.sha256(raw).hexdigest()
    props = (json.dumps(document, indent=2, ensure_ascii=False) + "\n").encode()
    index = json.loads((ROOT / INDEX).read_bytes())
    pins = {pin["path"]: pin for pin in index["authored_props"]}
    pins[PROPS] = {"path": PROPS, "sha256": hashlib.sha256(props).hexdigest()}
    index["authored_props"] = [pins[path] for path in sorted(pins)]
    (ROOT / PROPS).write_bytes(props)
    (ROOT / INDEX).write_text(json.dumps(index, separators=(",", ":"), ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
