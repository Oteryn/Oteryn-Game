"""Project the retained Spider Nest recipe into the existing World change content."""
import json
from pathlib import Path

from world_change_layers import merge_rows, render_layers

ROOT = Path(__file__).resolve().parents[3]
DIRECTORY = ROOT / "content/encounters/world-changes"
RECIPE_PATH = "tools/content-schema/world-authoring/spider-nest.json"


def recipe(root):
    return json.loads((root / RECIPE_PATH).read_bytes())


def project_layers(source):
    def tile(position, *appearances):
        return {"position": position, "flags": None,
                "entries": [[appearance, None, None] for appearance in appearances]}

    entry, arrival = source["entry"]
    exit_cell, return_cell = source["exit"]
    pads = [tile(arrival, 432), tile(exit_cell, 432), tile(return_cell, 432),
            tile(source["home"], 355)]
    return [
        {"key": source["open_layer"], "tiles": [tile(entry, 432), *pads]},
        # Web 12747 is decorative. A tile without walkable ground closes this entrance.
        {"key": source["sealed_layer"], "tiles": [tile(entry, 12747), *pads]},
    ]


def project(document, root=ROOT):
    source = recipe(root)
    merge_rows(document, "layers", project_layers(source))
    return merge_rows(document, "encounters", [source])


def main():
    source = recipe(ROOT)
    path = DIRECTORY / "layers.json"
    path.write_text(render_layers(project(json.loads(path.read_bytes()))))

    path = DIRECTORY / "owner-catalogue.json"
    catalogue = json.loads(path.read_bytes())
    row = next(entry for entry in catalogue["entries"] if entry["key"] == source["key"])
    row.update(status="QUALIFIED",
               reason="The saved nest selection owns entry, repeatable Mamma spawns and credited kills.",
               binding={"kind": "daily_encounter", "recipe": "content/encounters/world-changes/layers.json"})
    row.pop("missing_facts", None)
    path.write_text(json.dumps(catalogue, ensure_ascii=False, indent=2) + "\n")


if __name__ == "__main__":
    main()
