"""Generate Yakchal's native item-on-object callback from Crystal ritual evidence."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/quests/world-callbacks/ice-islands-ritual.json"


def position(x, y):
    return {"x": x, "y": y, "floor": -14}


def build():
    source = position(32205, 31002)
    return {
        "schema": 1,
        "callbacks": [{
            "key": "oteryn:quest-callback/ice-islands/awaken-yakchal",
            "quest": "oteryn:quest.the_ice_islands_quest",
            "trigger": "use",
            "selector": {"native": {"position": source, "ordinal": 3, "appearance": 7362}},
            "requires_world_admission": True,
            "lever": None,
            "reversible": False,
            "passages": [],
            "teleport": None,
            "storage": [],
            "offerings": [],
            "item_on_target": {
                "item": "oteryn:item.tibia.i3249",
                "count": 1,
                "reusable": True,
                "selected_instance": True,
            },
            "return_on_failure": False,
            "failure_message": "The sarcophagus is still cold from the last ritual. Try again after the cooldown.",
            "effects": {"shared_ritual": {
                "cooldown_ms": 86_400_000,
                "consume_one_in": 2,
                "first": {"position": source, "creature": "oteryn:creature.yakchal"},
                "area_min": position(32193, 30985),
                "area_max": position(32215, 31014),
                "waves": [
                    {"delay_ms": index * 10_000, "creature": f"oteryn:creature.{creature}",
                     "attempts": 70, "spawn_one_in": index + 2}
                    for index, creature in enumerate(
                        ("ice_golem", "ice_witch", "crystal_spider", "frost_dragon")
                    )
                ],
                "spawn_effect": 11,
                "retained_message": "Yakchal rises from the sarcophagus.",
                "consumed_message": "The frozen starlight breaks as Yakchal rises.",
            }},
            "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_ice_islands_quest/actions_yakchal.lua:1-44"],
        }],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    payload = json.dumps(build(), indent=2) + "\n"
    if args.check:
        if OUTPUT.read_text() != payload:
            raise SystemExit(f"stale generated callback: {OUTPUT}")
    else:
        OUTPUT.write_text(payload)


if __name__ == "__main__":
    main()
