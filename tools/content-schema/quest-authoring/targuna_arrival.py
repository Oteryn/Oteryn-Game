"""Lower Crystal's Targuna arrival tiles into the shared movement callback."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/quests/world-callbacks/targuna-arrival.json"
PREFIX = "oteryn:quest-progress/crystalserver/quest/u15_24/targuna/"
SOURCE = ("crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
          "data-global/scripts/quests/targuna/movements_main_continent_hint.lua:6-56")
TILES = (
    (31936, 31927), (31936, 31926), (31937, 31926), (31938, 31926),
    (31939, 31926), (31940, 31926), (31940, 31927), (31940, 31928), (31940, 31929),
)


def callback(suffix, tiles):
    positions = [{"x": x, "y": y, "floor": -7} for x, y in tiles]
    storage = [{"track": PREFIX + "main_continent_hint", "minimum": -1, "maximum": 0, "set": 1}]
    for track, maximum in (
        ("questline", 1), ("ancient_enemy/mission", 4),
        ("secondary_tasks/daily_reward", 2), ("secondary_tasks/deposit_gold", 2),
        ("secondary_tasks/stash_item", 2), ("secondary_tasks/take_from_stash", 2),
        ("secondary_tasks/withdraw_gold", 2),
    ):
        storage.append({"track": PREFIX + track, "minimum": 0, "maximum": maximum,
                        "set": 1, "at_least": True})
    return {
        "key": "oteryn:quest-callback/targuna-main-continent" + suffix,
        "quest": "oteryn:quest.targuna_quest",
        "trigger": "step_in",
        "selector": {"position": positions[0], "position_aliases": positions[1:],
                     "unique": None, "action": None, "appearance": None},
        "lever": None, "reversible": False, "requires_world_admission": True,
        "passages": [], "teleport": None,
        "storage": storage, "offerings": [], "return_on_failure": False,
        "failure_message": None, "sources": [SOURCE],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    # The StepIn selector accepts one position with up to seven aliases.
    callbacks = [callback("", TILES[:8]), callback("-east", TILES[8:])]
    raw = json.dumps({"schema": 1, "callbacks": callbacks}, indent=2) + "\n"
    if args.check:
        if OUTPUT.read_text() != raw:
            raise SystemExit("stale Targuna arrival callbacks")
    else:
        OUTPUT.write_text(raw)


if __name__ == "__main__":
    main()
