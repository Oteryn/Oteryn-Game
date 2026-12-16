"""Lower the Calassa action onto its existing native quest-door placement."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
BINDINGS = ROOT / "tools/content-schema/world-authoring/samples/quest-door-bindings.json"
OUTPUT = ROOT / "content/quests/world-callbacks/calassa-comb-door.json"

PREFIX = "oteryn:quest-progress/quest/u7_8/oriental_outfits/"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    bindings = json.loads(BINDINGS.read_bytes())
    (door,) = (row for row in bindings["bindings"] if row["track"] == PREFIX + "oriental_door")
    (pair,) = (row for row in bindings["pairs"] if row["closed"] == 5745)
    x, y, z = door["position"]
    position = {"x": x, "y": y, "floor": -z}
    callback = {
        "key": "oteryn:quest-callback/calassa-comb-door",
        # The NPC hand-ins own the donor's first-addon stage under the parent journal.
        "quest": "oteryn:quest.outfit_and_addon_quests",
        "trigger": "use",
        "selector": {
            "position": position, "ordinal": 1, "action": door["action"],
            "appearance": pair["closed"],
        },
        "lever": None,
        "reversible": False,
        "passages": [],
        "teleport": position,
        "effects": {"transform": pair["open"]},
        "storage": [
            {"track": PREFIX + "first_oriental_addon", "minimum": 1,
             "maximum": 1, "set": 1, "read_only": True}
        ],
        "character_requirements": {
            "outfit_addon": {"outfit": "oteryn:outfit.oriental", "addon": 1, "owned": False}
        },
        "offerings": [],
        "return_on_failure": False,
        "failure_message": "The door seems to be sealed against unwanted intruders.",
        "sources": [
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/others/actions_calassa_comb_door.lua:2-18",
            "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/scripts/quests/others/actions_calassa_comb_door.lua:2-18",
            "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/startup/tables/door_quest.lua:856",
        ],
    }
    data = (json.dumps({"schema": 1, "callbacks": [callback]}, indent=2) + "\n").encode()
    if args.check:
        if OUTPUT.read_bytes() != data:
            raise SystemExit(f"stale generated callback: {OUTPUT}")
    else:
        OUTPUT.write_bytes(data)


if __name__ == "__main__":
    main()
