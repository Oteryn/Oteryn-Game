"""Publish the retained Griffinclaw startup and botanist binding into source outfits."""

import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "content/quests/world-callbacks/source-outfits.json"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts"
CANARY = "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/scripts"
BLOOM = "quests/druid_outfits_quest/globalevents_druid_outfits_blooming_griffinclaw.lua"
HARVEST = "quests/the_explorer_society/actions_botanist.lua"
POSITION = {"x": 32024, "y": 32830, "floor": -4}


def callback():
    # Retained B3 top-level stack at Nargor: 4399, 4572, 5658, all bare.
    return {
        "key": "oteryn:quest-callback/druid-griffinclaw",
        "quest": "oteryn:quest.outfit_and_addon_quests",
        "trigger": "use",
        "selector": {
            "position": None,
            "appearance": None,
            "unique": None,
            "action": None,
            "native": {"position": POSITION, "ordinal": 2, "appearance": 5658},
        },
        "lever": None,
        "reversible": False,
        "passages": [],
        "teleport": None,
        "storage": [{
            "track": "oteryn:quest-progress/quest/u7_8/druid_outfits/griffinclaw_flower",
            "minimum": 0,
            "maximum": 1,
            "set": 1,
        }, {
            "track": "oteryn:quest-progress/quest/u7_8/druid_outfits/druid_hat_addon",
            "minimum": 1,
            "maximum": 1,
            "set": 1,
            "preserve": True,
        }],
        "state_operations": [{
            "track": "oteryn:quest-progress/quest/u7_8/druid_outfits/griffinclaw_harvest_time",
            "from": {"kind": "elapsed_at_least", "seconds": 20 * 60 * 60},
            "effect": {"kind": "set_now"},
        }],
        "offerings": [],
        "return_on_failure": False,
        "failure_message": "You just collected a fragile griffinclaw. At least wait for the rest of the plant to recover a bit before gathering more.",
        "sources": ["https://tibia.fandom.com/wiki/Blooming_Griffinclaw"] + [
            f"{donor}/{path}:{lines}:sha256:{digest}"
            for donor in (CRYSTAL, CANARY)
            for path, lines, digest in (
                (BLOOM, "1-40", "dfbb19aaa00c71ea6b8bdebbfcdc23e617464af4f061ebf3d9da729f0bcb5b11"),
                (HARVEST, "19-31", "937824de4ec311cf13633cedaee60bfdaaa0472b4baea8e84875c09afe39108b"),
            )
        ],
        "requires_world_admission": True,
        "item_on_target": {
            "item": "oteryn:item.tibia.i4867",
            "count": 1,
            "selected_instance": True,
            "replacement": "oteryn:item.tibia.i5937",
            "target_replacement": 5687,
        },
        "effects": {
            "magic": {"position": POSITION, "effect": 14},
            "startup_transform": {
                "dormant": 5687,
                "active": 5658,
                "interval_ms": 3_600_000,
                "one_in": 7,
                "active_intervals": [2, 6],
                "effect": 14,
            },
        },
        "success_message": "You collected a Griffinclaw sample.",
    }


def main():
    document = json.loads(OUTPUT.read_text())
    row = callback()
    rows = [entry for entry in document["callbacks"] if entry["key"] != row["key"]]
    document["callbacks"] = sorted([*rows, row], key=lambda entry: entry["key"])
    OUTPUT.write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n")


if __name__ == "__main__":
    main()
